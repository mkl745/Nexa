# ADR-0053: Async reactor + TLS termination + WebSocket — supersedes ADR-0018 §1 / ADR-0019 (Phase 13, 13B)

- **Status:** **Accepted — full 13B scope (2026-12-30, recorded via PD-28 / 13B-impl-5).** This ADR is the umbrella for the Phase 13B reactor + TLS + WebSocket slices; acceptance covers exactly: the `runtime/nexa-reactor` crate (13B-impl-1: Linux epoll, ≤12-site carve-out / +1 crate, inventory 97/37), the TLS-termination slice (13B-impl-2: `tls` feature, system OpenSSL, mTLS contract fixed per PD-24), the WebSocket slice (13B-impl-3: RFC 6455 minimal, PD-25 in-tree SHA-1 scoped to the handshake), the HTTP reactor-transport slice (13B-impl-4: `TransportKind`, `with_transport`, accept→reactor→wake→worker, §7 fallback parity), and the 13B-impl-5 closure work (supersession recording in ADR-0018 §1 / ADR-0019, this status line, `SECURITY_REVIEW.md` boundary table refresh, CI feature-enablement per PD-27, ≥10-minute bounded soak + parity evidence). Piecewise acceptance history: impl-1 (2026-12-28), impl-2 via ADR-0054/PD-20 (2026-12-28), impl-3 via PD-22…PD-25 (2026-12-28), impl-4 via PD-26 amendment (2026-12-29). **Remaining recorded limitations:** kqueue design-only / unverified (PD-17; closure is Linux-only); no data-plane reactor and no TLS on the reactor (TLS handshakes stay on blocking workers; impl-4 note); no throughput-superiority claim without the 13H method (§10 of the design); PD-25 in-tree SHA-1 scoped to the WS handshake only. **Acceptance does NOT extend beyond 13B** — no 13C/13D, no post-closure work, no default flip (PD-19 unchanged; thread-per-connection remains the default), TLS-on-reactor remains open and out of scope for 13B closure. PD-26 (design §5.2 GUID erratum) recorded 2026-12-29. **The acceptance covers exactly the 13B slices above; nothing else is authorized.**
- **Date:** 2026-12-28
- **Related:** [ADR-0006](ADR-0006-runtime-profile-architecture.md) (profiles), [ADR-0011](ADR-0011-concurrency-model.md) (language async contract — unchanged), [ADR-0016](ADR-0016-phase-08-implementation-deviations.md) §1 (no reactor in Phase 08), [ADR-0017](ADR-0017-toolchain-policy.md) (pinned toolchain), [ADR-0018](ADR-0018-performance-and-concurrency.md) (§1 only — server model; §2 methodology stands), [ADR-0019](ADR-0019-async-io-policy.md) (superseded in full for the I/O model), [ADR-0020](ADR-0020-erased-escaping-closures.md) (stale-handle pattern reused for reactor interests), [ADR-0024](ADR-0024-render-tree-and-hybrid-presentation.md) (n/a), [ADR-0010](ADR-0010-query-based-incremental-compilation.md) (H-4 note, §7 below), [PHASE_13_PLAN.md](../architecture/PHASE_13_PLAN.md) §5.13B (normative scope).
- **Design document:** `docs/architecture/PHASE_13_13B_DESIGN.md`.
- **Report:** `reports/PHASE_13_13B_DESIGN_REPORT.md`.

## Context

`PHASE_13_PLAN.md` §5.13B is normative for this milestone. Verbatim-relevant
requirements (restated, not abridged in effect):

1. Supersede ADR-0019's blocking-I/O-only policy with a new ADR: **async
   reactor for Linux (epoll) and macOS (kqueue)**, implemented as a **narrow
   `unsafe` carve-out** — raw `extern "C"` declarations; **no `libc`
   dependency exists today and none may be added without PD-7 authorization**
   (the owner may alternatively authorize the `libc` crate explicitly). The
   carve-out extends `tools/security/unsafe_inventory.py`'s baseline
   (`tools/security/unsafe_baseline.json`) with per-call-site justifications,
   and F-12D-03 obligations are satisfied file-by-file.
2. **TLS termination in the HTTP server** (system OpenSSL boundary **as
   today**; SNI / hostname verification on by default; no certificate file
   pathing beyond explicit config; min TLS 1.2, no fallback).
3. **WebSocket (RFC 6455)** minimal server: handshake, text/binary frames,
   ping/pong, close — opt-in, negotiated upgrade, `403` on non-upgrade
   paths; no subprotocol auto-negotiation without review.
4. **Keep thread-per-connection fallback** selectable by config; reactor is
   **not** a forced replacement.
5. Feed the H-4 incremental-granularity finding into the ADR-0010 scope
   discussion (note only; not a rewrite).
6. **Exit gates:** reactor correctness suite (partial reads/writes, EAGAIN,
   hangup races); bounded-thread soak vs baseline parity run; TLS handshake
   e2e (system trust + `with_ca_file`); WebSocket conformance vectors
   (handshake 101/400/403 paths, frame round-trips, close semantics);
   ASan/UBSan on generated C unaffected; both baselines green; ADR-0018/0019
   supersession recorded; `SECURITY_REVIEW.md` boundary table updated.
7. **Non-goals:** no kqueue verification in-sandbox (no macOS); no throughput
   superiority claim without 13H method; no removal of thread-per-connection.
8. **Dependencies:** 13A; owner ADR approving reactor design and the unsafe
   carve-out; PD-7 decisions recorded per dependency.

Current verified state (2026-12-28, branch `arena/7debe82d-nexa` @ `7852482`;
working tree recovered after a sandbox rollback and verified **byte-identical**
to origin before reset — see report §0):

- `runtime/nexa-async` — `unsafe` forbidden; task-level scheduler, `Clock`,
  `BlockingPool`; no readiness primitives (ADR-0019, ADR-0018 §1).
- `runtime/nexa-net` — `unsafe` forbidden; blocking sockets with deadlines.
- `runtime/nexa-http` — `unsafe` forbidden; accept-loop + bounded queue +
  N workers; `TLS termination` **not** inside the crate; `tls` feature with
  `nexa-tls` documented as the option (`lib.rs` security posture section).
- `runtime/nexa-tls` — system OpenSSL 3 via `#[link(+verbatim)]` to
  `libssl.so.3`/`libcrypto.so.3`; **no headers, no vendored crypto, no
  in-tree crypto primitives**; `TLS` floor `TlsVersion::Tls12` fatal-fail;
  SNI + hostname verification on by default (`SSL_set1_host`);
  `VerifyMode::None` exists only as `insecure()` for loopback tests;
  blocking handshakes (`TlsError::Unavailable` when no OpenSSL).
- The workspace sets `[workspace.lints.rust] unsafe_code = "forbid"`; the
  allowlist today is exactly `runtime/nexa-tls`, `runtime/nexa-db`,
  `runtime/nexa-platform/src/signals.rs`.
- `UNSAFE_INVENTORY.md` / `tools/security/unsafe_baseline.json` (generated /
  authoritative): **87 sites / 36 crates** — 70 `unsafe {` blocks +
  1 `unsafe fn` + 1 `unsafe fn`-pointer type + 4 `unsafe impl` +
  11 `extern "C"` items; 16/36 crates `forbid`, 2 `deny`, 2 `allow`
  (`nexa-tls`, `nexa-platform`), rest unlint-gated with zero sites
  (F-12D-03, Deferred).
  *Update 2026-12-28 (13B-impl-1): inventory now **97 sites / 37 crates**
  (10 new sites in `runtime/nexa-reactor`, all dispositioned; gate green;
  `docs/release/UNSAFE_INVENTORY.md` regenerated). Design-time numbers
  above are retained for the record.*
- `SECURITY_REVIEW.md` §5 boundary table records "system OpenSSL 3; no
  vendored crypto; no in-tree TLS" (12D/12E; 12E boundary re-verified).

## Decision (Proposed)

1. **Supersession scope.** ADR-0019 is superseded **in full for the I/O
   model** (policy switches from "all I/O blocking; task-level only", to
   "a readiness reactor is permitted as an **opt-in** transport alongside a
   mandatory blocking fallback"). ADR-0018 is superseded **only in §1**
   (thread-per-connection as the *only* server model) — its revisit criteria
   and benchmark envelope are re-scoped to apply to the fallback, and ADR-0018
   §2 (measurement methodology) is **unchanged**. ADR-0011's language-level
   async contract is unchanged. Nothing here relaxes `PD-2` / `PD-11`
   (default remains blocking thread-per-connection until a benchmark-guided
   owner flips the default).
2. **New crate `nexa-reactor`**, workspace member `runtime/nexa-reactor`,
   *optional, off by default* (`http` feature `reactor` in `nexa-http`).
   It provides **readiness only** (Linux epoll first; macOS kqueue behind the
   same trait, **unverified in-sandbox** — no macOS runner — see Non-goals).
3. **Narrow unsafe carve-out — enumerated before it is granted.** The crate
   declares (raw `extern "C"`, no `libc` — plan default; the owner may
   additionally authorize the `libc` crate under PD-7, which replaces these
   blocks with safe `libc` signatures; either route is one PD-7 decision,
   recorded here):

   **Linux (proposed):**
   - `epoll_create1`, `epoll_ctl`, `epoll_wait`, `epoll_pwait` (one
     `extern "C"` block, statically linux-only cfg)
   - `eventfd` (reactor wakeup) or `pipe2(O_CLOEXEC|O_NONBLOCK)` fallback
     — one `extern "C"` block or same block
   - `close`, `fcntl` (F_SETFL/O_NONBLOCK) — one `extern "C"` block or same
   - `accept4` (SOCK_NONBLOCK) — one `extern "C"` block or same

   **macOS (proposed, not verifiable here):**
   - `kqueue`, `kevent` (EVFILT_READ/WRITE, NOTE_EOF) — cfg(target_os = "macos")
     extern block

   Proposed new inventory baseline sites (design estimate; `unsafe_inventory.py
   --emit` fixes line numbers at impl): **≤ 12 sites**, broken down as:
   - **≤ 3 `extern "C"` items** (one per platform TU; the scanner counts the
     block, not the entries);
   - **≤ 6 `unsafe { }` blocks** (one per syscall wrapper: registration,
     deregistration, poll, eventfd read/write, close, fcntl), each with a
     per-call-site justification;
   - **≤ 2 `unsafe impl`** (`Send for Reactor` / `Send for Interest`;
     `Sync` is **not** granted — the fd is owned, only the reactor thread
     calls `epoll_*`);
   - **≤ 1 `unsafe fn`** (raw deregister-on-drop helper) at most.

   All sites classified `bounded` or `justified` with the SAME reviewer
   notation style as the `nexa-tls` records; **zero `unbounded` sites will be
   added or the carve-out must not land**.

   Proposed inventory delta: **87 sites / 36 crates → ≤ 99 sites / 37 crates**
   (+12 cap). The new crate counts toward the per-crate table;
   `docs/release/UNSAFE_INVENTORY.md` is regenerated (never hand-edited) and
   `unsafe_inventory.py --check` stays green in CI.
4. **`nexa-reactor` root gating** mirrors the existing carve-outs:
   crate-level `#![allow(unsafe_code)]` (scoped to the sys module) with the
   lint status recorded in the baseline (F-12D-03: the new crate must carry
   an explicit reviewed status — `allow` with a pointer here, **not**
   unlint-gated).
5. **Reactor ↔ `nexa-async` integration is additive:** the reactor is a
   *readiness driver* registered beside the existing timer/`Clock` driver —
   no modification of the timer driver or `BlockingPool`. Socket tasks become
   ordinary tasks whose awaits are woken by `epoll_wait`; cancellation is a
   generation-checked interest token (ADR-0020 pattern). **Level-triggered**
   readiness (never edge-triggered); reads/writes loop until `WouldBlock`.
6. **TLS termination stays on the system OpenSSL boundary** (plan normative).
   Inside the HTTP server the `tls` feature (`nexa-tls`) gains first-class
   server config: SNI/hostname verification on by default for clients
   (already `VerifyMode::System`), min `TLS 1.2` (already the fatal-fail
   floor), no ALPN (HTTP/1.1 only), **no resumption tickets**, **no cert
   file pathing beyond explicit config** (no reload — restart), optional
   `require_client_cert` (termination only; not parsed into identities —
   existing limitation restated, not lifted). **TLS is not put on the
   reactor path in 13B** — OpenSSL I/O on `epoll` needs `WANT_READ/WRITE`
   bridging that ADR does not grant; TLS connections go through the existing
   blocking workers. See §TLS design.
7. **WebSocket (RFC 6455) minimal server**, opt-in per route, off by
   default: strict upgrade negotiation (GET, `Upgrade: websocket`,
   `Connection: Upgrade`, `Sec-WebSocket-Key`, `Sec-WebSocket-Version: 13`);
   `403` on non-upgrade requests addressed to WebSocket routes (plan);
   `400` on malformed handshakes (plan); frames: text/binary, ping/pong,
   close; client frames MUST be masked (`1002` otherwise); server frames
   unmasked; message size cap and fragment reassembly cap (config, default
   1 MiB); control frames ≤ 125 bytes, no fragmentation; close handshake
   semantics per RFC 6455 §7 (echo close frame with same code; server MAY
   send its close immediately after receiving data); UTF-8 validation of
   text messages (`1007`); RSV1–3 must be zero, opcodes outside
   {0x0,0x1,0x2,0x8,0x9,0xA} → `1002`; **no extension negotiation**
   (`permessage-deflate` NOT offered); **no automatic subprotocol
   negotiation** (static configured list only; absent config ⇒ omit header;
   a route requiring a subprotocol fails closed with `400`); Origin checking
   fail-closed by default (`Origin` required to match configured allow-list;
   `*` explicit). SHA-1 for `Sec-WebSocket-Accept` is **in-tree safe Rust**
   (amended 2026-12-28 by PD-25, 13B-impl-3 continuation: the `nexa-tls::sys`
   boundary carries no SHA-1/EVP symbols, so the previously mandated
   system-OpenSSL vehicle would have required new bounded extern sites and
   exceeded the impl-3 zero-new-unsafe cap). Scope of the amendment, verbatim:
   *SHA-1 for WS handshake `Sec-WebSocket-Accept` per RFC 6455 is in-tree safe
   Rust (PD-25, 13B-impl-3); no other in-tree crypto unless separately
   authorized by a future ADR. Rationale: TLS is opt-in; WS over plain TCP
   must not require OpenSSL; SHA-1 here is a nonce mixer, not a security
   primitive.* The in-tree implementation lives behind the `ws` feature and is
   used only for the accept computation (FIPS 180-4 vectors in tests); no
   further in-tree cryptography is authorized by this decision.
8. **Thread-per-connection fallback is preserved**, default unchanged,
   selectable by config (`ServerBuilder`), reactor opt-in; both transports
   must pass the same `tests/reliability.rs` suite and a bounded-thread soak
   parity run before the reactor may become default (which requires a later
   owner ADR + benchmarks; **not this milestone**).
9. **H-4 note (§6 of the design doc).** The finding "no incremental
   speed-up observed (361.8 ms ≈ cold)" is recorded here as input to the
   ADR-0010 scope discussion: the reactor design is deliberately silent on
   incremental compilation granularity; closing H-4 stays with ADR-0010 and a
   future phase. No rewrite of ADR-0010.
10. **`SECURITY_REVIEW.md` boundary table update lands with the impl**
    (13B-impl checklist), not at design time — this session leaves the file
    untouched.

## Explicitly rejected alternatives

- **`libc` crate without PD-7 authorization.** Rejected by the plan; raw
  `extern "C"` it is (or owner may authorize `libc` — recorded as an open
  owner decision, §Open questions).
- **tokio / mio / async-std.** Rejected (unchanged from ADR-0019): would
  import an unaudited unsafe+threading stack whose policy cannot be granted
  by a sprint; std-only + vendored tree.
- **Edge-triggered readiness** (EPOLLET). Rejected: hangup/partial-write
  races; level-triggered is the parity-safe default.
- **TLS over the reactor** (OpenSSL on non-blocking fds, `SSL_ERROR_WANT_*`
  bridging). Rejected for 13B: doubles the OpenSSL state machine handling
  inside the new carve-out; TLS stays on blocking workers.
- **Vendored pure-Rust TLS (rustls + ring) now.** Rejected **for this
  milestone by the normative plan** ("system OpenSSL boundary as today") —
  see §Open questions: the owner direction at impl sign-off could swap the
  stack, which would be a **new vendoring proposal** requiring its own PD-7
  sign-off and a full 13B-impl-3 redesign; not decided here.
- **permessage-deflate / subprotocol auto-negotiation.** Rejected (plan:
  "no subprotocol auto-negotiation without review").
- **Removing thread-per-connection.** Non-goal (plan).

## PD bookkeeping

- **PD-2** (\"core language 100% safe\"): wording preserved; the reactor
  crate is a **runtime/C-layer** crate, outside the core language set, and
  the safe-subset claim is unaffected.
- **PD-3** (security disposition standard): every new unsafe site is
  `bounded`/`justified` with a reviewer note in `unsafe_baseline.json`;
  `unbounded` = the carve-out does not land. Owner accepts dispositions at
  ADR acceptance (this ADR stays Proposed until then).
- **PD-7** (dependency policy): no new `crates.io` dependencies in this
  design; `nexa-reactor` has **zero dependencies** beyond `std` + workspace
  crates. If `libc` or `sha1`/`rustls` is preferred by the owner, PD-7
  authorizations are recorded per dependency **before** impl.
- **PD-11** preserved (default behavior unchanged). **PD-14** triggers: a
  PD-14 review point is recorded for 13B at closure (revisit when the
  inventory grows or a third-party comparison is demanded).
- **F-12D-03:** the new crate carries an explicit lint status in the
  inventory (planned: `allow` with this ADR as justification); the 16
  pre-existing unlint-gated crates remain Deferred, separately tracked.

## Open questions — RESOLVED 2026-12-28 by PD-15 … PD-19

Recorded in `docs/release/PHASE_13_DECISIONS.md`: (1) raw `extern "C"`, no
`libc` (PD-15); (2) system OpenSSL stays, rustls+ring rejected for 13B
(PD-16); (3) Linux-only closure, kqueue design-only/unverified (PD-17);
(4) carve-out cap ≤ 12 sites / +1 crate **approved** with binding
conditions (PD-18); (5) reactor stays opt-in; thread-per-connection
remains default; flip needs a later owner ADR + parity evidence (PD-19).
TLS-on-reactor remains **open and out of scope for 13B closure**.

## Amendment 2026-12-29 — 13B-impl-4 (HTTP reactor transport) accepted for this slice only

Per the 13B-impl-4 session brief (owner-commissioned), the portion of this
ADR covering the **HTTP server reactor integration** — design
`PHASE_13_13B_DESIGN.md` §7 (fallback plan) and §8 row "13B-impl-2"
(renumbered: the commission's 13B-impl-4) — is accepted **for 13B-impl-4
scope only**. This umbrella records the acceptance; no new ADR is
created. Binding conditions, all carried into the 13B-impl-4 report:

1. **Feature:** `nexa-http` gains an off-by-default `reactor` cargo
   feature (`reactor = ["dep:nexa-reactor"]`), exactly decision 2. No
   other crate gains a feature. `default` stays empty.
2. **Config surface:** `ServerBuilder::with_transport(TransportKind)`
   with `TransportKind::{Blocking, Reactor}`; `Blocking` is the default
   and is unchanged in behavior and code path (PD-11 / PD-19). Reactor
   without the `reactor` feature is a **fail-closed** build error, never
   a silent fallback. No env-var switch is added (builder switch only).
3. **Split model (design §3.5):** one reactor thread per `Server`
   (`nexa-http-reactor`); the reactor owns listener readiness (epoll,
   level-triggered, `EPOLLIN | EPOLLOUT | EPOLLRDHUP` + `ERR|HUP`) and
   the shutdown `WakeHandle`; workers (`nexa-http-worker{N}`) are
   unchanged and execute `handle_connection` verbatim for both
   transports. **No epoll-driven data-plane I/O** (no non-blocking
   request reads on workers) is implemented or claimed in this slice;
   that model, if ever wanted, needs its own design and benchmark
   evidence (13H).
4. **TLS / WS composition (design §4.1, §3.6, §5.5):** the reactor
   never sees TLS records — `TlsAcceptor::accept` runs on the worker
   under the existing socket deadlines. WebSocket connections ride the
   same `handle_connection` worker path after the 101 upgrade. Both
   compositions are verified locally only (feature-enabled suites);
   **CI feature-enablement remains deferred to 13B-impl-5 (PD-21)**.
5. **Backpressure / limits / cancellation:** the bounded connection
   queue, `max_connections`, the rejection accounting, the graceful
   drain and `DrainReport` are reused unchanged; reactor mode changes
   only how accepted fds reach workers. Shutdown roused via the reactor
   `WakeHandle` (blocking mode keeps the throwaway-connection unblock,
   unchanged).
6. **Unsafe:** zero new sites. `nexa-http` stays `#![forbid(unsafe_code)]`;
   all new code is safe Rust (the fd→non-blocking fcntl happens inside
   `nexa-reactor`'s audited boundary; accepted sockets are restored to
   blocking mode by `nexa-net::TcpListener::try_accept`). Inventory
   stays at **97 sites / 37 crates**; any need beyond that is
   STOP → BLOCKED (PD-18, PD-22 pattern).
7. **No carryover to 13B-impl-5:** impl-5 (closure: supersession
   recording in ADR-0018/0019, SECURITY_REVIEW.md boundary table,
   CI feature-enabled parity + benchmark evidence per its commission)
   is **not** accepted or authorized by this amendment. PD-21 unchanged.
8. **kqueue:** remains design-only / unverified (PD-17). Reactor mode
   on non-Linux Unix targets fails closed (`ReactorError::UnsupportedPlatform`);
   Windows remains `compile_error!`.

**PD-26 (2026-12-29):** the design §5.2 magic-GUID erratum (RFC 6455
§1.3 GUID `258EAFA5-E914-47DA-95CA-C5AB0DC85B11`) is ratified; docs-only,
recorded in `docs/release/PHASE_13_DECISIONS.md` and amended in the
design document in the same commit. This amendment does not touch the
WS slice's acceptance (13B-impl-3 scope).

## Amendment 2026-12-30 — 13B closure finalization (PD-28)

Per the 13B-impl-5 session brief (owner-commissioned), acceptance of
this ADR's 13B scope is made final in this session:

1. ADR-0019 is **superseded in full** by this ADR (status line
   updated in the same commit; the document is retained).
2. ADR-0018 **§1 only** is superseded by this ADR (status line updated
   in the same commit; §2 measurement methodology and every other
   section unchanged).
3. This ADR's status is **Accepted — full 13B scope** (see the status
   line). The 13B slice set, the recorded limitations, and the
   explicit exclusion of anything beyond 13B are restated there.
4. `SECURITY_REVIEW.md` boundary table refreshed in the same session
   (boundary rows for unsafe inventory 97/37, TLS via system OpenSSL,
   WS RFC 6455 minimal with PD-25 SHA-1, reactor opt-in, PD-3
   dispositions preserved verbatim).
5. CI feature-enablement landed per PD-27: new opt-in
   `feature-enabled-13b` job (1.100.1) running the reactor / ws / tls /
   tls+ws+reactor suites; default jobs unchanged; feature-enabled
   failures are real. CI observation is recorded in the impl-5 report.
6. ≥10-minute bounded-thread soak on both transports (with TLS
   connections and WS round-trips in the workload) executed in this
   session; results in the impl-5 report. Bounded parity (fixed
   workload, identical counters) verified.
7. Benchmark vs thread-per-connection (throughput/latency deltas)
   is **deferred to 13H** per PHASE_13_PLAN.md §5.13H — no
   performance claim is made by this ADR or by the impl-5 report.

No other ADR status is touched by this amendment.

## Consequences

- Positive: honest supersession of a Phase 08 policy that was already
  labelled "future milestone requires a policy change first"; the unsafe
  boundary is enumerated in advance and stays audited; existing fallback and
  all existing tests are preserved.
- Negative: the carve-out is real FFI surface that must stay minimal;
  reviewers must resist adding syscalls (\"just one more\" is how allowlists
  rot); TLS-on-register remains blocking-only (documented).
- Invariant: **no `unsafe` outside `nexa-tls`, `nexa-db`,
  `nexa-platform/src/signals.rs`, and (upon acceptance) `nexa-reactor`.**
