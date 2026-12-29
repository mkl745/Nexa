# Phase 13B Design — Async reactor + TLS termination + WebSocket

**Date:** 2026-12-28
**Status:** **Design only. No implementation, no ADR acceptance, no baseline
edits, no gate removal, no frozen-crate edit is performed or authorized by this
document.** `ADR-0053` is **Proposed**. Implementation requires the owner's
acceptance of ADR-0053 plus a commissioned 13B-impl session.
**Branch:** `arena/7debe82d-nexa` @ `7852482` (HEAD at time of writing; working
tree verified byte-identical to origin after a sandbox rollback and reset —
see report §0).
**Scope authority:** `docs/architecture/PHASE_13_PLAN.md` §5.13B only. This
document invents no additional debt, feature, or phase boundary.
**Design record companion:** [ADR-0053](../decisions/ADR-0053-async-reactor-tls-websocket.md).

---

## 1. What §5.13B authorizes (reproduced)

> **Scope (bounded).** (1) Supersede ADR-0019's blocking-I/O-only policy
> with a new ADR: **async reactor** for Linux (epoll) and macOS (kqueue),
> implemented as a **narrow `unsafe` carve-out** (raw `extern "C"`
> declarations — **no `libc` dependency exists today and none may be added
> without PD-7 authorization**; alternatively the owner may authorize the
> `libc` crate explicitly). The carve-out extends the
> `tools/security/unsafe_inventory.py` baseline with per-call-site
> justifications and F-12D-03 obligations satisfied file-by-file. (2)
> **TLS termination in the HTTP server** (system OpenSSL boundary as
> today; SNI/hostname verification on by default; no certificate file
> pathing beyond explicit config; min TLS 1.2, no fallback). (3)
> **WebSocket (RFC 6455)** minimal server: handshake, text/binary frames,
> ping/pong, close — opt-in, negotiated upgrade, `403` on non-upgrade
> paths; no subprotocol auto-negotiation without review. (4) **Keep
> thread-per-connection fallback** selectable by config; reactor is not a
> forced replacement. (5) Feed the H-4 incremental-granularity finding
> into the ADR-0010 scope discussion (note only; not a rewrite).
>
> **Dependencies.** 13A (not strictly technically, but the fences and the
> release narrative both want 13A first); owner ADR approving the reactor
> design and the unsafe carve-out; PD-7 decisions recorded per dependency.
> **Exit gates.** reactor correctness suite (partial reads/writes, EAGAIN,
> hangup races); bounded-thread soak vs baseline parity run; TLS handshake
> e2e (system trust + `with_ca_file`); WebSocket conformance vectors
> (handshake 101/400/403 paths, frame round-trips, close semantics);
> ASan/UBSan on generated C unaffected; both baselines green; ADR-0018/0019
> supersession recorded; `SECURITY_REVIEW.md` boundary table updated.
> **Non-goals.** No kqueue verification in-sandbox (no macOS); no throughput
> superiority claim without 13H method; no removal of thread-per-connection.

Everything below is a design for exactly this scope. Anything adjacent
(HTTP/2, ALPN, TLS resumption, streaming bodies, `permessage-deflate`,
subprotocol auto-negotiation, reactor-resident TLS) is **out of scope**.

---

## 2. As-is map (verified on disk, this session)

| Component | Today (HEAD `7852482`) | Role in 13B |
|---|---|---|
| `runtime/nexa-async` | `#![forbid(unsafe_code)]`; task scheduler, `Clock` (timers), `BlockingPool`; no readiness primitives (ADR-0019 §Scope) | Gains the reactor as an **additive readiness driver** beside `Clock`; tasks wake on socket readiness. **Cannot** carry unsafe ⇒ reactor lives in its own crate |
| `runtime/nexa-net` | `forbid(unsafe_code)`; blocking sockets with deadlines (`NetConfig`, `NetStack`); `Transport` trait (`stream.rs`) | Unchanged; `TcpStream` remains the fallback transport. Reactor interests wrap `RawFd`/`AsRawFd` without touching `nexa-net` |
| `runtime/nexa-http` | `forbid(unsafe_code)`; accept thread → bounded queue (`VecDeque<Box<dyn Transport>>`) → N workers; `ServerBuilder`; `tls` feature declared (`tls = ["dep:nexa-tls"]`) but **no code references nexa-tls yet**; HTTP/WS not implemented | Gains (a) reactor transport selection behind config; (b) TLS termination wiring (`tls` feature becomes real); (c) WebSocket route upgrade handshake (feature `ws` or same `tls`-style feature) |
| `runtime/nexa-tls` | system OpenSSL 3; `#[link(+verbatim)]` sonames; blocking; min TLS 1.2 fatal-fail; SNI; `VerifyMode::System` default; `ServerConfig { cert_chain, private_key, min_version, client_auth }`; `TlsAcceptor::accept(TcpStream) -> TlsStream`; `TlsStream: Read+Write+Transport` | Stays the **only** TLS stack. Server-side termination inside `nexa-http` calls `TlsAcceptor::accept` on accepted sockets on **blocking workers** (never on the reactor path in 13B) |
| unsafe allowlist | `nexa-tls`, `nexa-db`, `nexa-platform/src/signals.rs` | Proposed addition: `nexa-reactor` (one new audited crate) |
| `unsafe_baseline.json` / `UNSAFE_INVENTORY.md` | 87 sites / 36 crates (70 blocks, 1 fn, 1 fnptr, 4 impl, 11 extern "C"; 16/36 forbid, 2 deny, 2 allow) | 13B-impl-1 adds ≤ 12 proposed sites / 37 crates; CI gate must stay green |

Frozen stages (`compiler/nexa-parser`, `compiler/nexa-sema`,
`compiler/nexa-hir`) are **not touched** — the reactor/TLS/WS work is
runtime/C-layer.

## 3. Reactor design (Linux epoll; macOS kqueue design-only)

### 3.1 Crate shape — `runtime/nexa-reactor` (new, Proposed)

```
runtime/nexa-reactor/
  Cargo.toml            # zero deps (std + workspace); feature `macos-kqueue` for cfg docs
  src/
    lib.rs              # public API; #![allow(unsafe_code)] scoped to sys
    sys_linux.rs        # extern "C" decls + epoll/eventfd wrappers (cfg target_os = linux)
    sys_macos.rs        # extern "C" decls + kqueue/kevent wrappers (cfg target_os = macos)
    reactor.rs          # Reactor, Interest registry, generation tokens
    readiness.rs        # ReadinessFlags, InterestId
```

`nexa-reactor` is **readiness only**. It never performs I/O on user buffers;
the HTTP/WS layer still calls `Read`/`Write` on the socket (non-blocking mode
set on accept/registration). This keeps the unsafe surface to the syscall
gate, not the data path.

### 3.2 Unsafe carve-out — exact enumerated sites (Proposed)

Linux (`sys_linux.rs`), raw `extern "C"`, no `libc`:

| # | Site | Class | JD-note (baseline) |
|---|---|---|---|
| 1 | `extern "C" { epoll_create1, epoll_ctl, epoll_wait (or epoll_pwait), eventfd, close, fcntl, accept4 }` block | `extern_c` | Reviewed Linux man-page signatures; no Rust memory crosses unaudited; only POD args (fds, flags, pointers to `epoll_event` laid out as repr(C)) |
| 2 | `unsafe { epoll_create1(EPOLL_CLOEXEC) }` | `unsafe_block` | Returns fd ≥ 0 or -1; ownership tracked by `Reactor::new`/`Drop` |
| 3 | `unsafe { epoll_ctl(ep, EPOLL_CTL_ADD, fd, &mut ev) }` | `unsafe_block` | `ev` is a local repr(C); fd owned by caller contract |
| 4 | `unsafe { epoll_ctl(ep, EPOLL_CTL_DEL/MOD, fd, &mut ev) }` | `unsafe_block` | DEL ignores `ev` on Linux ≥ 2.6.9; lifetime local |
| 5 | `unsafe { epoll_wait(ep, buf.as_mut_ptr(), max, timeout) }` | `unsafe_block` | `buf` sized `max * size_of::<epoll_event>()`; kernel writes ≤ max |
| 6 | `unsafe { eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK) }` | `unsafe_block` | Wakeup channel; reactor-internal |
| 7 | `unsafe { read/write/close } on wakeup fd` via thin wrappers | `unsafe_block` | 8-byte counter; EAGAIN tolerated |
| 8 | `unsafe { fcntl(fd, F_SETFL, O_NONBLOCK | …) }` | `unsafe_block` | Required for reactor readiness semantics |
| 9 | `unsafe { accept4(fd, &mut addr, &mut len, SOCK_NONBLOCK | SOCK_CLOEXEC) }` | `unsafe_block` | Falls back to `accept` + `fcntl` on `EINVAL`/unsupported |

macOS (`sys_macos.rs`, **unverified — cfg docs only**):

| # | Site | Class | JD-note |
|---|---|---|---|
| 10 | `extern "C" { kqueue, kevent }` block | `extern_c` | Signatures transcribed from macOS SDK man pages |
| 11 | `unsafe { kqueue() / kevent(...) }` wrappers ×3 (register, poll, wakeup via EVFILT_USER) | `unsafe_block` ×3 (collapsed to 1-2 sites in baseline emit if emitted together) | Unverified in sandbox — blocked under U-1; must not land without a macOS run |
| 12 | `unsafe impl Send` for the kqueue handle | `unsafe_impl` | Ownership as with epoll |

**Also required: ≤ 2 `unsafe impl` total** (`Send for Reactor`, not `Sync`;
`Sync` deliberately NOT granted), landing in either TU. The
`nexa-tls`-style `#![allow(unsafe_code)]` is scoped to `sys_*` modules;
the rest of the crate is ordinary safe code (no unsafe).

**Total proposed cap: ≤ 12 sites / +1 crate (36 → 37 crates; 87 → ≤ 99
sites).** Zero `unbounded`. If implementation needs more than the cap, the
carve-out stops and the owner re-opens this ADR.

**PD-7 note:** no `crates.io` dependency is added. If the owner instead
authorizes the `libc` crate (decision #1 of the brief), sites #1 and #10
disappear into `libc`'s own audit surface; the call sites become ordinary
`unsafe { libc::epoll_*(..) }` blocks and the baseline delta is recomputed
by `unsafe_inventory.py --emit` at impl time. Either route is one PD-7
decision.

**F-12D-03:** the new crate carries an explicit reviewed lint status in the
baseline (planned: `allow` with ADR-0053 pointer). The 16 pre-existing
unlint-gated crates remain Deferred (F-12D-03) — out of scope here.

### 3.3 Level-triggered, edge-never

`EPOLLIN | EPOLLOUT | EPOLLRDHUP`, **no** `EPOLLET`. `epoll_wait` returns
readiness; workers loop `read`/`write` until `WouldBlock`. `RDHUP` treats
hang-up as readiness so the HTTP layer sees a normal EOF, not ambiguity;
the `hangup races` correctness gate covers partial-read-then-hangup.

### 3.4 Interest registry + generation tokens

- `Reactor::register(fd, events) -> InterestId`; `InterestId { slot: u32, generation: u64 }`.
- Deregistration on `Drop`; stale tokens fail closed (`interest(id) -> Option<Interest>`), same pattern as ADR-0020 generation-checked handles.
- The registry lives in safe code inside `nexa-reactor`; only the syscall wrappers are unsafe.

### 3.5 Integration with `nexa-async` (additive, timer driver untouched)

- The reactor spawns **no** threads of its own at design time; `nexa-async`'s
  timer/`Clock` driver remains the scheduler's only built-in driver. The
  HTTP reactor path owns one dedicated reactor thread per `Server`
  instance (name `nexa-http-reactor`), plus the existing N workers.
- Workers own sockets in reactor mode? **No** — split model:
  - **Reactor thread**: `epoll_wait` → readiness → wakes a `Waker` for the
    connection task (registered in the shared `nexa-async` runtime).
  - **Worker threads**: unchanged; execute the connection task (read
    request → route → write response) exactly as today.
  - Cancellation: drop the connection task; its `Interest` `Drop`
    deregisters the fd (`EPOLL_CTL_DEL`).
- Backpressure: bounded connection queue is reused **unchanged**; reactor
  mode only changes *how* accepted fds reach workers, not the caps.
- Fallback parity: both transports feed the same `handle_connection` path,
  so all `tests/reliability.rs` cases apply to both, gated by an env var /
  builder switch (`with_transport(TransportKind::{Blocking, Reactor})`).

### 3.6 WebSocket-on-reactor is out of scope for 13B

WS connections in 13B run on the same model as HTTP: level-triggered
readiness → wake connection task → worker does the I/O. No
edge-triggered/write-side buffering optimizations.

## 4. TLS termination design (system OpenSSL boundary — plan normative)

### 4.1 Where TLS lands

TLS terminates **in `nexa-http`**, on accepted sockets, on blocking
workers. The reactor does not see TLS records. `TlsAcceptor::accept` is
blocking but bounded by the existing socket deadlines (`NetConfig`-style
timeouts applied before handshake); a stalled handshake is just a slow
connection under the same queue/backpressure rules.

### 4.2 Configuration surface (explicit, bounded)

`ServerBuilder` gains (13B-impl-2):

```rust
// with the `tls` feature (nexa-tls):
.with_tls(TlsServerConfig {
    cert_chain: PathBuf,   // explicit; no default discovery; required
    private_key: PathBuf,  // explicit; required
    min_version: TlsVersion::Tls12,   // fatal-fail floor, cannot be lowered
    client_auth: Option<PathBuf>,     // optional CA → require_client_cert
})
```

- No ALPN (HTTP/1.1 only), no session tickets, no keylog, no resumption
  configuration exposed — deliberately.
- Certificates are loaded once at `Server::build`; reload = restart.
- `insecure()` is unavailable on the server path; client-side
  `VerifyMode::None` remains confined to `nexa-tls` test-only constructors.
- Missing OpenSSL → `TlsError::Unavailable` → server refuses to start when
  `with_tls` is configured (fail-closed), never plaintext fallback.
- SNI: server-side cert is static (no SNI-based cert selection); client
  hostname verification in `nexa-tls` already on for outbound. SNI on the
  *server* = honor the client's SNI only to select among a static
  single-cert config (i.e., accept it, ignore it beyond logging). No
  multi-cert routing in 13B.
- `SECURITY_REVIEW.md` boundary-table row "HTTP / net / TLS" is updated at
  impl time (13B-impl-5 checklist), not now.

### 4.3 Integration test gates (13B-impl-2)

- Loopback TLS handshake vs a test CA (`with_ca_file` on the client side).
- System-trust path exercised via `VerifyMode::System` (client config
  sanity check; no network egress).
- Handshake failure (wrong cert, expired/mismatch, TLS 1.1-only peer if
  constructible) → request fails, connection closes, no crash, no
  plaintext fallback.
- `TlsError::Unavailable` path: simulated missing libs (env var off, e.g.
  `NEXA_TLS_LIB_DIR=/nonexistent` build) → server errors at startup.

### 4.4 Owner decision #3 (TLS library) — recorded, not decided

Plan §5.13B normative text: **system OpenSSL boundary as today**. This
design keeps it. The owner brief permits a vendored pure-Rust proposal to
be *recorded* — it is not adopted; if the owner wants rustls + ring, it is
a **new vendoring proposal** with PD-7 decisions per crate (ring carries
significant unsafe that would enter the inventory), and 13B-impl-3 (TLS
step) is redesigned accordingly. The rest of 13B (reactor, WS, fallback) is
unaffected. Mark in ADR-0053: **OPEN — owner sign-off required before
13B-impl-2 if this changes.**

## 5. WebSocket (RFC 6455) minimal server design

### 5.1 Scope and non-scope

In: handshake (GET + Upgrade), text/binary frames, ping/pong, close;
opt-in per route; negotiated upgrade; 403 on non-upgrade requests to WS
routes; 400 on malformed handshakes; no subprotocol auto-negotiation.

Out: extensions (`permessage-deflate` and all others — RSV bits must be 0);
subprotocol auto-negotiation (configured allow-list only, static);
fragmented control frames; HTTP/2; permessage compression; WS-over-reactor
optimizations.

### 5.2 Handshake (strict)

Request must satisfy, else **400** with `problem+json` (no detail leaked):

- method `GET`; HTTP/1.1+
- `Upgrade: websocket` (case-insensitive token match, exact value
  `websocket`)
- `Connection: Upgrade` (token list contains `Upgrade`)
- `Sec-WebSocket-Key`: base64, decodes to exactly 16 bytes
- `Sec-WebSocket-Version: 13`
- Path routes to a WS-enabled route **and** the request is an upgrade;
  non-upgrade request to a WS route → **403** (plan, fail-closed)
- `Origin`: if the route/server configures an allow-list, the Origin must
  match; missing Origin with a configured allow-list → **403**; allow-list
  absent ⇒ 403 (fail-closed) — explicit `allow_origins = ["*"]` opts out
- `Sec-WebSocket-Protocol`: if the route configures a static list, the
  client's offered protocols are intersected; no match ⇒ the header is
  **omitted** (RFC 6455 §4.1: server MAY omit) — *not* 4xx; a route marked
  `require_protocol = true` with no match ⇒ **400** (documented choice).
  **No client-supplied value is ever echoed without being in the static
  list.**
- `Sec-WebSocket-Extensions`: any value present ⇒ ignored (none offered).
- `Host` required (HTTP/1.1).

Response on success: **101**, `Upgrade: websocket`, `Connection: Upgrade`,
`Sec-WebSocket-Accept: base64(sha1(key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"))`.

*(Amended 2026-12-29 per PD-26 — the GUID above was misprinted in the
original text as `258EAFA5-E914-47DA-95CA-5AB5A6C58437`; RFC 6455 §1.3
defines `258EAFA5-E914-47DA-95CA-C5AB0DC85B11`, the only value consistent
with the RFC's worked example. The behavior was always correct; see the
13B-impl-3 report §0 and PD-26.)*

`Sec-Accept` uses a minimal in-tree safe-Rust SHA-1 (`ws` feature scope,
FIPS 180-4 vectors), per PD-25 / the ADR-0053 decision-7 amendment — the
original sentence here ("system OpenSSL's SHA-1 via the `nexa-tls::sys`
boundary, ≤ 2 new bounded extern sites") is superseded and is kept only
as history. SHA-1 here is the RFC-mandated handshake hash, not a security
primitive for data.

### 5.3 Frame codec (minimal, strict)

```
FIN|RSV(3)|opcode(4) | MASK|len(7/16/64) [+ 4-byte mask] [+ 8-byte ext len]
```

- Opcodes accepted: `0x1` text, `0x2` binary, `0x8` close, `0x9` ping,
  `0xA` pong, `0x0` continuation. Anything else → close `1002`.
- RSV1–3 non-zero → close `1002` (no extensions).
- Client→server frames MUST be masked; unmasked → close `1002`.
- Server→client frames unmasked.
- Control frames (`0x8/0x9/0xA`): payload ≤ 125; fragmented control → `1002`.
- Message caps: `max_message_bytes` (default **1 MiB**) and
  `max_frame_bytes` (default 256 KiB) — config; exceeding → close `1009`.
- Text messages: strict UTF-8 validation on the reassembled message →
  failure close `1007`.
- Fragmentation: continuation frames reassemble with interleaved control
  frames allowed; a new data frame while a fragmented message is open →
  `1002`.
- Unknown/unsupported → close, never panic, never log raw payloads.

### 5.4 Close semantics (RFC 6455 §7)

- On receiving close: respond with close frame echoing the status code
  (or `1000` if none) and the same reason (≤ 123 bytes), then close TCP.
- On send: close handshake is server-initiated for shutdown paths (e.g.,
  request shutdown) — send close `1001` (going away) during graceful
  shutdown drain.
- Abnormal TCP drop: connection task exits; no response required.
- `1006` is **never sent on the wire** (it is a local-only code).
- Status codes validated: 1005/1006/1015 must not be sent; peer-sent
  reserved codes → `1002`.

### 5.5 Connection lifecycle integration

WS connections ride the same `handle_connection`-style worker path as
HTTP keep-alive, with a router branch: after the 101 upgrade the connection
task loops on frame decode instead of request-line parse. Ping/pong
heartbeats are application-opt-in (the library sends pong automatically;
automatic *ping* is not implemented in 13B — documented).

### 5.6 Conformance gates (13B-impl-4)

Handshake vectors: 101 happy path; 400 each malformed field; 403
non-upgrade to WS route; 403 Origin mismatch; 400 `require_protocol`
unmet; 101 without subprotocol when client offers unknown ones
(header omitted). Frame vectors: round-trip text/binary (masked client),
ping→pong, unmasked client frame → `1002`, fragmented message, oversize →
`1009`, invalid UTF-8 → `1007`, close echo with code, reserved code
rejected, `1015` rejected on the wire.

## 6. H-4 incremental-granularity finding — ADR-0010 scope note (not a rewrite)

The Phase 12F measurement stands: `build` shows no incremental speed-up
(361.8 ms ≈ cold) on the sampled workloads. This design records that the
**reactor milestone is orthogonal** to incremental compilation granularity;
nothing in 13B (crates, syscalls, TLS, WS) changes or is intended to change
the query-incremental boundary in ADR-0010. The finding is carried as
input to the ADR-0010 scope discussion exactly as `PHASE_13_PLAN.md` §5.13B
item 5 directs:

- The question H-4 poses (\"why is a body edit as expensive as a cold
  build?\") is an **incremental-compilation** question: dependency-graph
  granularity, query partitioning, rustc re-query cost. The runtime has no
  bearing on it.
- Recommended next step (for 13H/owner, **not 13B**): extend ADR-0010's
  scope note with a dedicated probe before any claim of incremental
  benefit; until then all performance statements that mention incremental
  compilation remain fenced per ADR-0018 §2 / PD-12 (no claims).
- No ADR-0010 edit is performed here; if the owner wants the scope note
  amended, that is a separate small change with its own review.

## 7. Thread-per-connection fallback plan (preserved, default)

- `ServerBuilder::with_transport(TransportKind)` selects `Blocking`
  (default, unchanged) or `Reactor` (opt-in, requires `reactor` feature).
- Default remains `Blocking`; `PD-11` and ADR-0018 §1's default stand.
  Flipping the default requires a later owner ADR + 13H benchmark evidence
  — explicitly out of scope.
- Fallback must remain fully functional: all HTTP/1.1 behavior,
  `Reliability` suite, `Security` suite, graceful drain — identical code
  path except accept→worker hand-off. Reactor mode and blocking mode share
  `handle_connection` verbatim.
- Config surface is additive only; existing serialized configs remain
  valid (no migration).
- Soak parity run (exit gate): ≥ 10 min bounded-thread soak on both
  transports; assert identical success counters, zero leaked sockets,
  zero panics; record thread counts (baseline must not regress).

## 8. Proposed 13B-impl sub-milestone plan

Each step: **docs + code + tests + report section in one commit** (or a
small ordered series); branch `arena/7debe82d-nexa`; push, no force-push;
PR #49 stays unmerged (owner merges).

| Step | Scope | Allowlist touched | Exit evidence |
|---|---|---|---|
| **13B-impl-1** | `nexa-reactor` crate: sys TU (Linux), registry, generation tokens, level-triggered readiness, wakeup fd; baseline extension + per-call-site records; `UNSAFE_INVENTORY.md` regenerated | `nexa-reactor` new; `unsafe_baseline.json`; `unsafe_inventory.py` (check only) | Linux epoll correctness suite green (partial R/W, EAGAIN, hangup races, stale-token); inventory check green; `nexa-async` untouched; ASan/UBSan n/a (no generated C) |
| **13B-impl-2** | HTTP `reactor` feature: `TransportKind` config, accept→reactor→wake→worker path, `ServerBuilder::with_transport`; fallback unchanged | `runtime/nexa-http` (+feature), no new allowlist | `reliability.rs` matrix green on **both** transports; blocking default byte-identical behavior; bounded-thread soak parity run recorded |
| **13B-impl-3** | TLS termination in `nexa-http` behind `tls` feature: `with_tls`, startup fail-closed, `TlsAcceptor` on blocking workers; doc + e2e tests | `runtime/nexa-http`, docs (`SECURITY_REVIEW.md` boundary table **row update** — this is the authorized edit point) | Loopback TLS e2e (test CA, `with_ca_file` client), system-trust sanity, wrong-cert/expiry fail, missing-OpenSSL fail-closed startup, no ALPN negotiated |
| **13B-impl-4** | WebSocket minimal server behind `ws` feature: handshake (§5.2), codec (§5.3), close semantics (§5.4), route opt-in, 403/400 matrix, conformance tests | `runtime/nexa-http` (+`ws` feature), `nexa-tls::sys` (+≤ 2 bounded sites for SHA-1 or in `nexa-reactor` — decision recorded in impl-1 ADR update) | Conformance vectors green (§5.6); no subprotocol echoed without allow-list; Origin fail-closed tests |
| **13B-impl-5** | ADR-0053 Proposed → Accepted (owner sign-off), supersession recorded in ADR-0018/0019 (status lines), `SECURITY_REVIEW.md` boundary table final, report, both baselines re-verified, CI green; RC tag untouched | docs only | CI green at final head; baselines 166/1350/0 (or delta explained); report complete |

**13B-impl-2 and 13B-impl-3 are order-independent** but must both land
before 13B-impl-4 (WS needs the HTTP server in final shape). 13B-impl-1
blocks all. **Do not start any 13B-impl in this session.**

**PD-7 ledger:** no new `crates.io` deps in any step; new vendoring (if
owner chooses rustls/ring) = separate proposal before 13B-impl-3; `libc`
authorization replaces raw externs in 13B-impl-1.

**F-12D-03 at impl:** every new file under `nexa-reactor` carrying an
unsafe block opens with the justification pointer; inventory diff reviewed
line-by-line; count ≤ cap or stop.

## 9. Risks and honest unknowns

| Risk | Severity | Handling |
|---|---|---|
| kqueue unverifiable in sandbox (U-1, no macOS) | Design risk | kqueue is **design-only**; 13B closes Linux-only with a recorded `BLOCKED-resource` note for macOS verification; owner decides on a macOS runner budget |
| OpenSSL blocking on workers stalls under slow handshakes | Low | Same caps as HTTP today; soak test must include TLS connections; bounded by `max_connections` |
| Unsafe cap exceeded during impl | Medium | Hard stop at >12 new sites; ADR-0053 re-open or BLOCKED |
| Inventory drift (hand-edited `.md`) | Low | `UNSAFE_INVENTORY.md` is generated; `--check` in CI |
| `nexa-tls` SHA-1 reuse stretches its scope | Low | RFC 6455-mandated handshake hash only; documented; or moved to `nexa-reactor` crate if owner prefers crate boundaries |
| WS keep-alive/heartbeat interplay with drain | Low | Close `1001` on shutdown; documented |

## 10. What this design does not claim

- No throughput superiority of reactor over blocking (needs 13H harness).
- kqueue works — **not verified**, macOS only.
- WebSocket interoperability beyond the §5.6 vectors — not tested against
  browsers/other stacks in CI.
- TLS-on-reactor — not supported, not claimed.
- PD-2 was amended — it was not; runtime C-layer is outside the language
  core set, as today.
