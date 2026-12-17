# Phase 08 Report — Runtime and Backend Platform

- Date: 2026-12-17
- Branch: `arena/d26a58c1-nexa` (base `ff543bfe389243d0e4ab7e69da435183fc967fe0`)
- HEAD at report time: tip of `arena/d26a58c1-nexa` (commit list in §8)
- Status: **PASSED_WITH_DOCUMENTED_LIMITATIONS**
- Phase 09: **unblocked** (8A–8F complete with real code, passing tests and
  commits), **not started** — this report is the end of the phase.
- Environment: 2 vCPU, 3926 MiB RAM, Linux 6.1.158, all cargo commands run
  `--offline` (std-only, no crates.io).
- Toolchain caveat: the repository pins `1.100.1` in `rust-toolchain.toml`, but
  only `rustc 1.97.0` was obtainable in this sandbox, so every number and every
  "passes" below was measured on **1.97.0**. See §9 for the one visible
  consequence.

## 1. Executive summary

Phase 08 delivered a working runtime and backend platform, built from a state
where **none of it existed**. The previous attempt at this phase ended with
status *Incomplete*: at the base commit the tree contained only
`runtime/nxr-core` (a C header/lifecycle pair) and status-only documents that
correctly said no runtime, async engine, networking, server, database adapter or
sample service existed.

This run built all of it, in eight sub-milestones, each with code, tests and its
own commit:

| Crate / binary | What it is | Tests |
| --- | --- | --- |
| `nexa-runtime-core` | process lifecycle, module graph, resource ledger, metrics, diagnostics, error model | 36 |
| `nexa-async` | executor, timers, cancellation tree, channels, async mutex/semaphore/notify, blocking pool, deadlock detection | 51 |
| `nexa-net` | TCP/UDP with deadlines, half-close, connection accounting, `Transport` trait | 13 |
| `nexa-tls` | TLS 1.2/1.3 over OpenSSL 3 (server + client), no custom crypto | 10 |
| `nexa-http` | HTTP/1.1 server + client, router, middleware, JSON, validation, logging, config | 76 |
| `nexa-db` | SQLite 3 adapter: pool, statements, transactions, migrations, error classification | 21 |
| `nexa-platform` | profiles, layered configuration, module selection, packaging, signal shutdown | 31 |
| `nexa-server` | notes service on the whole stack (real process, real SQLite, real SIGTERM) | 7 |
| `nexa-bench` | measurement harness (HTTP / DB / async) | — |

Workspace total: **466 passing tests** (245 of them in the Phase 8 crates; the
rest are the existing compiler crates), `cargo clippy --all-targets` clean on
every crate touched, `cargo fmt --all --check` clean.

The status is *PASSED_WITH_DOCUMENTED_LIMITATIONS* rather than plain PASSED
because four capabilities described in ADR-0011/ADR-0012 are **not** in the
tree: an `epoll` reactor, `derive(JsonCodec)`, TLS termination inside the HTTP
server, and container packaging. Those are recorded in
`docs/decisions/ADR-0016-phase-08-implementation-deviations.md` and section 9,
together with a fifth deviation (direct SQLite FFI instead of a NIDL-generated
wrapper) that costs no capability and is not counted here.

## 2. Handoff audit

Read before writing code: `docs/NEXA_MASTER_PROMPTS.md`, `project.md`, Phase
01–07 reports, `docs/architecture/RUNTIME_ARCHITECTURE.md`,
`docs/architecture/BACKEND_ARCHITECTURE.md`, ADR-0001/0004/0005/0006/0011/0012,
the six status documents for Phase 08, `runtime/nxr-core/nxr_runtime.h` and
`compiler/nexa-codegen-c/src/emit.rs`.

Facts established by inspection rather than by trusting the reports:

* The compiler's C backend emits direct `nx_*` helper calls; the C runtime is
  header-oriented plus a small lifecycle unit. It compiles clean with
  `cc -std=c11 -Wall -Wextra -Werror` and its own test exits 0.
* `./target/debug/nexa run examples/native/01_hello.nx` and
  `02_arithmetic_and_control.nx` execute; `examples/language/valid_core.nx`
  fails with `E0105` (an inherited compiler limitation, unrelated to this phase).
* No `rustdoc` ships with the toolchain, so every test command uses
  `--lib --tests`; doc-tests are not run anywhere in this phase.
* The sandbox has `libsqlite3.so.0` (3.40.1), `libssl.so.3`/`libcrypto.so.3`
  (OpenSSL 3.0.20) but **no** `-dev` packages (no headers, no unversioned
  symlinks), no PostgreSQL, no Docker, no crates.io.
* In the previous attempt's report the status was *Incomplete*; nothing in the
  tree contradicted that, so the phase was re-run from scratch rather than
  patched.
* `rust-toolchain.toml` pins `1.100.1`; the sandbox has `1.97.0` and no network
  to fetch another toolchain, so Phase 8 code was written to compile on **both**
  (no 1.98–1.100 features, no new `clippy` lints relied upon). One pre-existing
  `#[allow(clippy::chunks_exact_to_as_chunks)]` in `compiler/nexa-build` (and a
  copy in `nexa-codegen`) is an *unknown lint* on 1.97.0 and a valid allow on
  1.100.1 — an artefact of the older compiler, not of this phase.

## 3. Sub-milestones

### 8A — Runtime core (`864b0b0`)

`nexa-runtime-core`: `Runtime::{new, register_module, start, shutdown, state,
is_ready, resources, metrics, modules, track, diagnostics}`, `RuntimeConfig`
(profile, resource limits, shutdown grace, panic policy), `Module` trait with
dependency ordering, cycle detection and rollback of partially started modules,
`ModuleRegistry`, `ResourceRegistry` + `ResourceGuard` (ledger with per-class
live/bytes/peak/rejected counters), `Metrics`, `Diagnostics`, and a
`RuntimeError`/`ErrorKind` model with context chains.

Tests: 21 unit + 15 integration (`tests/lifecycle.rs`). Commit `864b0b0`.

Limits: no custom global allocator (allocation caps are **not** enforced), no RAII
for foreign handles, no structured concurrency in the core, no signal handling,
not `no_std`. Documented in `docs/runtime/RUNTIME_API.md`.

### 8B — Async runtime (`2db389b`)

`nexa-async`: `AsyncRuntime` with a FIFO run queue and N workers, a dedicated
timer driver thread (min-heap), `spawn`/`spawn_named`/`spawn_with_token`/
`spawn_blocking`, `JoinHandle` (`id`, `abort`, `is_finished`, …), `Sleep`/`Timer`,
`CancellationToken` tree, `TaskScope` (structured concurrency), bounded/unbounded
channels, `oneshot`, async `Mutex`/`Semaphore`/`Notify`, a wait-for graph that
**breaks** cycles with a `DeadlockReport`, a bounded blocking pool, and
`shutdown(grace)` reporting `completed`/`cancelled`/`stayed_alive`.

Four real bugs were found and fixed while writing the tests: a lost-wakeup
ordering, a `Weak<Task>` registry leak, a panic-payload downcast that used the
wrong reference, and stats races shared across test threads.

Tests: 27 unit + 24 integration. Commit `2db389b`. Model: `docs/runtime/ASYNC_MODEL.md`.

### 8C — Networking and TLS (`346ffdb`)

`nexa-net`: `NetStack`/`NetConfig` with connect/read/write deadlines, `TcpStream`,
`TcpListener`, UDP sockets, half-close, connection accounting against
`max_connections`, and a `Transport` trait the server programs against.
`nexa-tls`: OpenSSL 3 behind one audited FFI module — `TlsAcceptor`/`TlsConnector`,
`TlsStream`, `HandshakeInfo{version,cipher}`, TLS 1.3 minimum, explicit CA
verification, `TlsError::Unavailable` (never a silent plaintext fallback).

Tests: `nexa-net` 3 unit + 10 integration; `nexa-tls` 3 unit + **7 handshake
integration tests** (real localhost handshakes, TLS-version enforcement,
untrusted-cert rejection, key/cert mismatch, 256 KiB payload, post-close EOF).
Commit `346ffdb`.

Limits: no ALPN (HTTP/1.1 only), no session resumption, no mTLS identity
mapping, no certificate hot-reload, blocking handshakes.

One trap is worth recording because it cost real time: in OpenSSL 3,
`SSL_CTX_ctrl(SSL_CTRL_OPTIONS=32, …)` silently does nothing. Use the exported
`SSL_CTX_set_options`; use `SSL_CTX_ctrl(123, …)` for the minimum protocol
version; `SSL_get_verify_result` returns 18 under `SSL_VERIFY_NONE`, so it must
only be consulted when verification was requested.

### 8D — Backend framework (`5da9898`)

`nexa-http`: HTTP/1.1 request parser (request line, headers, `Content-Length`
and chunked bodies) with caps and smuggling defences, keep-alive, bounded
connection queue, worker pool, graceful drain, `/healthz` + `/readyz`, RFC 1123
`Date` without a date library, `Router` (params, wildcards, `HEAD`→`GET`, `405` +
`Allow`), `Middleware`/`Next`/`MiddlewareStack`, `Validator`, own JSON
(`Value`/`ToJson`/`FromJson`, depth 64, duplicate keys and lone surrogates
rejected), `ServerConfig`, `Secret`, `JsonLogger`/`CapturingLogger`/`AccessLog`/
`RequestIdLayer`/`TimeoutLayer`, `HttpError` → RFC 7807 `problem+json` with a
private `internal_detail`, and a minimal blocking client.

Tests: 53 unit + 16 integration (`tests/server.rs`: real sockets, keep-alive,
concurrency, drain, 413/431/405/415/422 shapes, async handlers with and without a
runtime). Commit `5da9898`.

### 8E — Database adapter (`1b64b08`)

`nexa-db`: SQLite 3 through the system library's stable C API (linked by exact
soname via `#[link(modifiers = "+verbatim")]`, no headers). `Connection`,
`Statement`, `Row`, `Transaction` (BEGIN IMMEDIATE, rollback on drop), bounded
`DbPool` with checkout timeout and broken-connection recycling, `Migrator`
(forward-only, one transaction per migration, `verify_not_ahead`), `DbError`
classified from extended result codes, `Param`/`DbValue` with JSON rendering
(BLOBs as base64 objects).

Real integration tests: 3 unit + 18 integration against real files and `:memory:`
— CRUD, injection payloads stored as data, constraint classification, transaction
semantics, 64 KiB blob and embedded NUL roundtrip, statement reuse, open modes
(missing file, read-only, not-a-database), migrations (idempotent, failed
migration not recorded, ahead-of-binary refusal), pool (4 threads × 25
transactional writes, exhaustion timeout, broken recycling). Commit `1b64b08`.

**PostgreSQL: not implemented, and not mocked.** There is no server, no `libpq`
and no network to obtain either. This is a documented capability gap, not a
BLOCKED milestone: the milestone asked for one connector with real tests, and
SQLite satisfies that (see `docs/backend/DATABASE.md` §"Why SQLite and not
PostgreSQL").

### 8F — Profiles and packaging (`3535050`)

`nexa-platform`: four profiles whose defaults are real (worker counts, body caps,
deadlines, shutdown grace, pool size, log format, TLS requirements) and whose
invariants survive every override (`production`/`edge` refuse plaintext HTTP
off-loopback; `edge` requires TLS). Layered configuration (profile → JSON file →
`NEXA_*` env) with strict unknown-key rejection, credential-looking keys rejected
with guidance, provenance tracking, and a canonical rendering + FNV-1a
fingerprint. An `Application` trait composes an app from `PlatformDeps`
(config, optional pool, logger, optional runtime). Modules are real: disabling
`db` hands `None` to the app and creates no file; disabling `http` runs
migrations with no listener. Platform-owned `/healthz` and a `/readyz` that
probes SQLite. `SIGTERM`/`SIGINT`/`SIGUSR1` handled with async-signal-safe atomic
stores. Packaging derives a systemd unit and a `0600` environment file from the
effective configuration.

Tests: 20 unit + 11 integration (end-to-end HTTP+SQLite, module disabling,
migration ordering before router construction, startup abort, in-flight drain,
real signal delivery, provenance, packaging contents, profile caps). Commit
`3535050`.

This commit also fixed a latent linking bug: `nexa-db` and `nexa-tls` used
`cargo:rustc-link-arg`, which does **not** propagate to dependent crates, so any
binary linking them failed to resolve `sqlite3_*`/`SSL_*`. Both now use
`#[link(modifiers = "+verbatim")]`.

### 8G — Sample application (`8975f04`)

`backend/nexa-server`: a notes service (`serve`, `migrate`, `check-config`,
`pack`, `version`) with a repository (parameterised SQL, transactions for
note+audit, optimistic concurrency via `version`, LIKE search with a bound and
escaped pattern, stats, purge), REST endpoints
(`/api/notes`, `/api/notes/{id}`, `/api/notes/{id}/audit`, `/api/stats`,
`/api/maintenance/purge`, `/api/async/ping`, `/`), problem+json errors, CLI flag
parsing (including `--flag=value`), startup self-check, and a signal-driven drain
that prints a machine-readable report.

Tests: 7 integration that spawn the **real binary**, drive it over sockets, and
then send a real `SIGTERM` (exit code 0, `drained=true`), reopen the database
read-only to prove persistence, run 4×10 concurrent writes through a 3-connection
pool, and exercise `migrate`/`check-config`/`pack`/invalid-config/edge-without-TLS.
Commit `8975f04`.

### 8H — Performance and reliability (`c7cd7cb`, `577fedb`)

`runtime/nexa-http/tests/reliability.rs` (7 tests): slow-loris cut off by the read
deadline with the server still serving; 20 abandoned connections not killing a
worker; 8 hostile payloads rejected without a panic and counted; a connection
flood beyond the queue that still recovers; `max_requests_per_connection`
enforced exactly; **1000 requests with no file-descriptor or thread growth**
(`/proc/self/fd`, `/proc/self/status`); a 64 KiB response served while a request
above the body cap gets 413.

`tools/nexa-bench` measures HTTP (new-connection and keep-alive), SQLite and the
async runtime in-process, so every number in section 6 is reproducible on this
machine with one command.

Commit `c7cd7cb`. While writing the HTTP documentation the HEAD path was audited
and found wrong (the server wrote a body for `HEAD`), fixed in `577fedb` with a
test that asserts the raw wire bytes end at the header terminator.

## 4. Verification evidence

All commands were run in this session, offline, with the 1.97.0 toolchain.

```sh
cargo build --offline --workspace
cargo test  --offline --workspace --lib --tests      # 466 passed, 0 failed
cargo clippy --offline --workspace --all-targets      # Phase 8 crates clean
cargo fmt --all --check                               # clean
cargo test  --offline -p nexa-db -p nexa-tls --lib --tests   # real SQLite + real OpenSSL
cargo run   --offline -p nexa-server -- check-config \
  --config backend/nexa-server/config/production.json
cargo test  --offline -p nexa-server --tests          # spawns the real binary
cargo build --release --offline -p nexa-bench
./target/release/nexa-bench all
```

Per-crate test counts (passed): `nexa-runtime-core` 36, `nexa-async` 51,
`nexa-net` 13, `nexa-tls` 10, `nexa-http` 76 (53 unit + 16 server + 7
reliability), `nexa-db` 21 (3 + 18), `nexa-platform` 31 (20 + 11),
`nexa-server` 7. Phase 8 total **245**; workspace total **466**.

Clippy, whole workspace, `--all-targets`: every Phase 8 crate is warning-free.
Exactly two warnings are emitted, both `unknown lint: clippy::chunks_exact_to_as_chunks`
in `compiler/nexa-build` and `compiler/nexa-codegen` — pre-existing allows that
are valid on the pinned 1.100.1 and unknown on 1.97.0 (see §2). The
`warning: nexa-db@0.1.0: linking SQLite 3 …` / `nexa-tls … linking OpenSSL 3 …`
lines are `cargo:warning` notices printed by those build scripts on purpose;
they are not lints. `nexa-tls` had two `clippy::duplicated_attributes` warnings
during this phase (two `#[link]` attributes, one per soname, necessarily sharing
`kind`/`modifiers`); they are now suppressed in `sys.rs` with a comment
explaining why the duplication is required.

C runtime check (unchanged, re-run at handoff):

```sh
cc -std=c11 -Wall -Wextra -Werror runtime/nxr-core/nxr_runtime.c \
   runtime/nxr-core/test_runtime.c -o /tmp/nxr-runtime-test && /tmp/nxr-runtime-test
# exit 0
```

## 5. Acceptance criteria

| Criterion (from the phase brief) | Result | Evidence |
| --- | --- | --- |
| Runtime executes compiler-generated programs reliably | **PASS (scoped)** | `nexa run` executes the native examples; the `nx_*` helper contract is compiled and tested with `-Werror`; the C lifecycle test passes. The *Rust* runtime does not embed generated C and no async state machines are emitted by the compiler yet. |
| Async tasks and cancellation tested | **PASS** | `nexa-async`: 51 tests incl. lost-wakeup, abort, token trees, scope drain, channel closure, deadlock breaking, shutdown reporting. |
| Backend service runs and passes integration tests | **PASS** | `nexa-http` 76 tests + `nexa-server` 7 tests against a real child process. |
| Real DB integration verified | **PASS (SQLite)** | 18 integration tests against real files/`:memory:`; sample service persists across a real shutdown. PostgreSQL unsupported (documented). |
| Profiles genuinely modular | **PASS** | Module on/off changes what is opened; invariant checks survive overrides; two profiles differ in enforced limits (tests). |
| Performance and reliability documented | **PASS** | Section 6 + section 7, reproducible with `nexa-bench` and `reliability.rs`. |
| Security limitations explicit | **PASS** | `docs/backend/SECURITY.md` (implemented vs missing, operator checklist, two `unsafe` boundaries). |

## 6. Performance (release build, 2 vCPU, this machine)

`./target/release/nexa-bench all` (8 clients × 800 requests, 5 000 DB rows,
20 000 async tasks). Two consecutive runs, to show the spread rather than a
cherry-picked peak:

| Scenario | Run A | Run B |
| --- | --- | --- |
| HTTP new connection per request | 21 477 rps, p50 301 µs, p95 664 µs, p99 1 152 µs | 24 414 rps, p50 277 µs, p95 527 µs, p99 757 µs |
| HTTP keep-alive | 35 590 rps, p50 51 µs, p95 294 µs, p99 3 055 µs | 60 294 rps, p50 54 µs, p95 215 µs, p99 399 µs |
| SQLite transactional insert (batch 100) | 67 461 rows/s | 60 908 rows/s |
| SQLite point lookup by primary key | 127 567/s | 123 768/s |
| SQLite indexed scan (`LIMIT 20`) | 40 968 scans/s | 40 006 scans/s |
| async spawn + complete | 307 205 tasks/s | 243 355 tasks/s |
| async timer wakeups (2 ms sleeps) | 111 950/s | 337 904/s |

Concurrency sweep (separate invocation, `nexa-bench http --clients N --requests R`;
the bench sizes the server's worker pool to `N`, so this measures the same
software at different concurrency, not one fixed server):

| Clients × requests | keep-alive | new connection per request |
| --- | --- | --- |
| 1 × 800 | 57 726 rps, p50 15 µs, p99 41 µs | 16 599 rps, p50 54 µs, p99 110 µs |
| 8 × 800 (table above) | 35 590–60 294 rps, p50 51–54 µs | 21 477–24 414 rps, p50 277–301 µs |
| 32 × 100 | 69 827 rps, p50 77 µs, p99 6 525 µs | 15 769 rps, p50 1 875 µs, p99 7 971 µs |

Source files for the two full runs: `/tmp/bench1.txt`, `/tmp/bench_final.txt`.

Reading these honestly:

* Keep-alive is 1.7–3.5× faster than connection-per-request and cuts p50 latency
  by ~5× at low concurrency (24× at 32 clients); connection setup dominates the
  non-keep-alive path, which is expected for blocking sockets that must
  `connect` on loopback for every request.
* Beyond 8 clients the connection-per-request path gets *worse* (15.8k rps,
  p50 1.9 ms at 32 clients) while keep-alive keeps climbing: 32 workers competing
  for 2 CPUs spend their time in accept/connect rather than in the handler. This
  is the clearest cost of the thread-per-connection model recorded in ADR-0016.
* Latency p99 grows sharply at 32 clients (6.5 ms keep-alive, 7.9 ms new
  connection) because there are only 2 CPUs and the workers are the concurrency
  limit. The server does not degrade into errors: **0 errors in every run**.
* One accounting artefact worth recording rather than hiding: run A's in-process
  server line read `accepted=6458 completed=6457 in_flight=1` — the snapshot was
  taken between an accept and that connection's completion. Run B read
  `6458/6458/0`. No leaked connections: the process exits and the following DB
  and async phases run normally.
* The 2 ms timer column is noisy (112k vs 338k wakeups/s) because the machine has
  2 cores and the timer driver shares them; the operation is "5 000 concurrent
  sleeps complete", which finishes in 15–45 ms either way, i.e. deadlines are
  batched rather than serialised.
* The DB numbers are single-threaded through one connection; the pool exists for
  concurrency, not for a throughput multiplier on one core.

## 7. Reliability

| Property | Test | Result |
| --- | --- | --- |
| Slow-loris is cut off, server keeps serving | `a_slow_client_is_disconnected_by_the_read_deadline` | 408 or close within the read deadline (< 3 s asserted) |
| Abandoned connections do not kill a worker | `a_client_that_disappears_mid_request_does_not_kill_a_worker` | 20 resets, single-worker server still answers, clean drain |
| Hostile input never panics | `garbage_input_is_rejected_without_panicking` | 8 payloads → 400/413/414/431/505 or close; `parse_errors` counted |
| Overload is bounded and recoverable | `connections_beyond_the_queue_are_refused_but_the_server_survives` | accepts stay responsive, refusals counted, recovery verified |
| Connection reuse is capped | `the_per_connection_request_cap_is_enforced` | exactly 3 requests, then `Connection: close` |
| No descriptor/thread leaks | `file_descriptors_and_threads_do_not_leak_across_a_thousand_requests` | ≤ +8 fds, ≤ +2 threads after 1 020 requests |
| Large responses vs body caps | `a_response_larger_than_the_body_cap_is_served_and_a_request_above_it_is_refused` | 64 KiB out, 413 in |
| Graceful drain under load | `graceful_shutdown_drains_an_in_flight_request`, `shutdown_drains_an_in_flight_request` (platform) | in-flight request completes, `drained=true` |
| Real signal handling | `shutdown_signals_are_installed_and_observable`, sample-app SIGTERM test | flag set by a real signal; exit 0 with a drain report |
| Data survives a crash-free restart | sample-app test reopens the SQLite file read-only | rows and both migrations present |

## 8. Commits

```
864b0b0 runtime(8A): add nexa-runtime-core with lifecycle, resources, modules, diagnostics
2db389b runtime(8B): add nexa-async executor, timers, cancellation, channels, blocking pool
346ffdb runtime(8C): add nexa-net (TCP/UDP, timeouts, accounting) and nexa-tls (OpenSSL 3)
64a60d7 style(runtime): apply rustfmt to the 8A-8C runtime crates
5da9898 feat(nexa-http): Phase 8D backend framework (HTTP/1.1 server, router, middleware, JSON, config, logging)
1b64b08 feat(nexa-db): Phase 8E database adapter - SQLite 3 connector with pool, transactions, migrations
3535050 feat(nexa-platform): Phase 8F runtime profiles, module selection, packaging and signal shutdown
8975f04 feat(nexa-server): Phase 8G sample backend service (notes API) on the real runtime
c7cd7cb test(8H): reliability suite for nexa-http and the nexa-bench measurement harness
577fedb fix(nexa-http): never write a body for HEAD responses
7cd2231 chore(nexa-tls): explain and silence clippy::duplicated_attributes
6008bde docs(phase-08): document the database adapter, the security boundary and the phase result
```

## 9. What works, what does not, and why

### Works (verified in this session)

* `cargo test --offline --workspace --lib --tests` → 466 passed, 0 failed.
* `cargo clippy --offline --workspace --all-targets` → no warnings in the Phase 8
  crates; `cargo fmt --all --check` → clean.
* `cargo run -p nexa-server -- serve --config …` serves the notes API; CRUD,
  validation, conflict, audit, stats, async handler all behave as documented.
* `SIGTERM` → drain report, exit 0, data persisted.
* Real SQLite transactions, migrations and pool concurrency.
* Real TLS 1.2/1.3 handshakes through OpenSSL 3 (7 tests).
* Profiles change enforced behaviour; unsafe plaintext production binds are
  refused.
* Measured throughput/latency and the reliability suite above.

### Does not work / is not implemented (and why)

| Gap | Why | Where recorded |
| --- | --- | --- |
| `epoll`/reactor-based async I/O | Out of budget for one phase; `nexa-async` is a scheduler and `nexa-net` is blocking with deadlines. A half-working reactor would have been worse than an honest thread pool. | ADR-0016 §1, `ASYNC_MODEL.md` limits |
| TLS inside the HTTP server | `nexa-tls` works but wiring OpenSSL into accept/read/write (partial reads, WANT_READ/WANT_WRITE, `shutdown_notify`) is its own milestone; the `tls` feature is reserved. Terminate at a proxy. | ADR-0016 §4, `SECURITY.md` |
| `derive(JsonCodec)` | No proc-macro dependency available offline; hand-written `ToJson`/`FromJson` instead. | ADR-0016 §2 |
| PostgreSQL connector | No server, no `libpq`, no network, no Docker. Writing it against a mock would falsify the acceptance criterion. | `DATABASE.md`, ADR-0016 §3 |
| Container packaging | No Docker daemon; a `Dockerfile` would be untested text. systemd unit + env file are generated and tested instead. | ADR-0016 §5 |
| Authentication / authorization / rate limiting / CORS / CSRF | Explicitly out of scope; documented as missing, with an operator checklist. | `SECURITY.md` |
| Allocation caps in the runtime ledger | Requires a custom global allocator; the ledger counts declared bytes only and the docs say so. | `RUNTIME_API.md` limits |
| Compiler-emitted async state machines executing on the Rust runtime | The compiler does not emit them yet (MIR lowering work); the C runtime is a helper set, not an async ABI. | `RUNTIME_API.md` |
| Doc-tests | The 1.97.0 toolchain ships no `rustdoc`; every test command uses `--lib --tests`. | this report §4 |
| Verification on the pinned toolchain | Only 1.97.0 was installable here; `rust-toolchain.toml` pins 1.100.1. The code targets both, but a CI run on 1.100.1 is still owed (it would also clear the two `unknown lint` warnings). | this report §2, §4 |
| Fuzzing | Only 8 adversarial payloads, no coverage-guided corpus. | `SECURITY.md` |

## 10. Sub-milestone status

| Milestone | Status | Commit | Tests |
| --- | --- | --- | --- |
| 8A Runtime core | **complete** | `864b0b0` | 36 |
| 8B Async runtime | **complete** | `2db389b` | 51 |
| 8C Networking + TLS | **complete** | `346ffdb` | 13 + 10 |
| 8D Backend framework | **complete** | `5da9898` | 76 |
| 8E Database adapter | **complete (SQLite)** | `1b64b08` | 21 |
| 8F Profiles + packaging | **complete** | `3535050` | 31 |
| 8G Sample application | **complete** | `8975f04` | 7 |
| 8H Performance + reliability | **complete** | `c7cd7cb`, `577fedb` | 7 + bench harness |

No sub-milestone is *partial* or *blocked*. The gaps in section 9 are scope
decisions inside completed milestones, each with an owner document.

## 11. Phase 9 readiness

Per the phase rule (Phase 9 only if 8A–8F are complete with real code, tests and
commits): **yes, Phase 9 is unblocked.**

Carry-over list that Phase 9 must schedule explicitly rather than assume:

1. Reactor-based async I/O (or a documented decision to keep the thread-pool
   model), and socket readiness integration in `nexa-async`.
2. TLS termination inside `nexa-http` (or a formal "always behind a proxy"
   decision) using the existing `nexa-tls`.
3. A second database connector when a server and client library are available.
4. Container packaging, once a container runtime exists to test it.
5. Compiler-emitted async state machines executing on a runtime ABI.
6. A verification pass on the pinned toolchain (1.100.1): `cargo test --workspace
   --lib --tests`, `cargo clippy --all-targets`, and `cargo doc`/doc-tests, none
   of which could run exactly as pinned in this sandbox.

Phase 9 was **not** started; this report ends the phase.

## 12. Reproduce this report

```sh
export PATH=/tmp/arena-rust-installed/prefix/bin:$PATH CARGO_HOME=/tmp/cargo-home

cargo test  --offline --workspace --lib --tests
cargo clippy --offline --workspace --all-targets
cargo fmt --all --check

cargo test  --offline -p nexa-db  --lib --tests     # real SQLite
cargo test  --offline -p nexa-tls --lib --tests     # real OpenSSL handshakes
cargo test  --offline -p nexa-server --tests        # real child process + SIGTERM

cargo build --release --offline -p nexa-bench
./target/release/nexa-bench all
./target/release/nexa-bench http --clients 32 --requests 100
```

## 13. Required outputs

| Output | Status |
| --- | --- |
| Runtime core and async engine | `runtime/nexa-runtime-core`, `runtime/nexa-async` |
| Networking modules | `runtime/nexa-net`, `runtime/nexa-tls` |
| Backend MVP | `runtime/nexa-http`, `runtime/nexa-platform` |
| One DB adapter (or documented BLOCKED) | `runtime/nexa-db` (SQLite, verified); PostgreSQL documented as unsupported |
| Sample service | `backend/nexa-server` |
| `docs/runtime/RUNTIME_API.md` | rewritten |
| `docs/runtime/ASYNC_MODEL.md` | rewritten |
| `docs/runtime/PROFILES.md` | rewritten |
| `docs/backend/HTTP_SERVER.md` | rewritten |
| `docs/backend/DATABASE.md` | rewritten |
| `docs/backend/SECURITY.md` | rewritten |
| `reports/PHASE_08_REPORT.md` | this document |
| ADR for the deviations | `docs/decisions/ADR-0016-phase-08-implementation-deviations.md` |

**Final status: PASSED_WITH_DOCUMENTED_LIMITATIONS.**
