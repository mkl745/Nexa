# Phase 08 Report — Runtime and Backend Platform

- Date: 2026-12-17
- Branch: `arena/d26a58c1-nexa` (base `ff543bfe389243d0e4ab7e69da435183fc967fe0`)
- HEAD at report time: tip of `arena/d26a58c1-nexa` (commit list in §8)
- Status: **PASSED_WITH_DOCUMENTED_LIMITATIONS**
- Phase 09: **unblocked** (8A–8F complete with real code, passing tests and
  commits), **not started** — this report is the end of the phase.
- Follow-up (2026-12-17): the two open items — toolchain mismatch and benchmark
  methodology — are decided and recorded in **§14**, ADR-0017 and ADR-0018.
- Verification (2026-12-17): every claim below was re-run and pasted in
  [the verification transcript](#verification-transcript-2026-12-17-paste-of-the-recorded-runs);
  all six commands exit 0. The async scope is now explicit in the runtime docs
  and ADR-0019, and the CI carry-over is labelled at the end of this report.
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
| `nexa-runtime-core` | process lifecycle, module graph, resource ledger, metrics, diagnostics, error model | 37 |
| `nexa-async` | executor, timers, cancellation tree, channels, async mutex/semaphore/notify, blocking pool, deadlock detection | 52 |
| `nexa-net` | TCP/UDP with deadlines, half-close, connection accounting, `Transport` trait | 13 |
| `nexa-tls` | TLS 1.2/1.3 over OpenSSL 3 (server + client), no custom crypto | 10 |
| `nexa-http` | HTTP/1.1 server + client, router, middleware, JSON, validation, logging, config | 76 |
| `nexa-db` | SQLite 3 adapter: pool, statements, transactions, migrations, error classification | 21 |
| `nexa-platform` | profiles, layered configuration, module selection, packaging, signal shutdown | 31 |
| `nexa-server` | notes service on the whole stack (real process, real SQLite, real SIGTERM) | 7 |
| `nexa-bench` | measurement harness (HTTP / DB / async) | — |

Workspace total: **468 passing tests** (247 of them in the Phase 8 crates; the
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
cargo test  --offline --workspace --lib --tests      # 468 passed, 0 failed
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
`nexa-server` 7, plus 2 doc-example mirrors. Phase 8 total **247**; workspace total **468**.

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
| Async tasks and cancellation tested | **PASS** | `nexa-async`: 52 tests incl. lost-wakeup, abort, token trees, scope drain, channel closure, deadlock breaking, shutdown reporting. |
| Backend service runs and passes integration tests | **PASS** | `nexa-http` 76 tests + `nexa-server` 7 tests against a real child process. |
| Real DB integration verified | **PASS (SQLite)** | 18 integration tests against real files/`:memory:`; sample service persists across a real shutdown. PostgreSQL unsupported (documented). |
| Profiles genuinely modular | **PASS** | Module on/off changes what is opened; invariant checks survive overrides; two profiles differ in enforced limits (tests). |
| Performance and reliability documented | **PASS** | Section 6 + section 7, reproducible with `nexa-bench` and `reliability.rs`. |
| Security limitations explicit | **PASS** | `docs/backend/SECURITY.md` (implemented vs missing, operator checklist, two `unsafe` boundaries). |

## 6. Performance (release build, 2 vCPU, this machine)

**Superseded by a methodology fix — read [ADR-0018](../docs/decisions/ADR-0018-performance-and-concurrency.md)
before quoting anything here.** The first version of this section reported two
`all` runs whose numbers differed by 50 % and one of which printed
`in_flight=1`. The causes were measured and removed: runs of 71–180 ms, a server
worker count that changed with the client count, and totals read before the last
connection was accounted for. The harness now warms up, runs for a fixed
duration, samples `ServerStats` during the load and waits for quiescence.

Environment: Intel Xeon @ 2.60 GHz, **2 vCPU**, 3 940 MiB, Linux 6.1.158, rustc
1.97.0, release profile, SQLite 3.40.1, `--offline`.

### Headline: 8 clients, 4 workers, 2 s (`--seconds 2`), 6 runs

| Metric | keep-alive | connection per request |
| --- | --- | --- |
| throughput (rps) | 51 161 / 53 257 / 54 421 / 48 874 / 55 091 / 54 908 → **median 53.3 k** | 22 897 / 24 188 / 20 990 / 22 469 / 17 408 / 17 947 → **median 21.7 k** |
| p50 | 48–54 µs | 270–368 µs |
| p95 | 141–196 µs | 612–855 µs |
| p99 | 333–411 µs | 1.0–2.2 ms |
| errors | 0 in all six | 0 in all six |
| `in_flight` at quiescence | 0 in all six | 0 in all six |

Within one invocation the spread is ±6 % (keep-alive); across invocations it is
larger (a sweep invocation measured 37–42 k for the same configuration), which is
why the range is printed instead of a single number.

### Client-concurrency curve at a **fixed** server configuration (4 workers, 2 s, 2 runs each)

| Clients | keep-alive rps | p50 | p99 | connection-per-request rps | p50 | p99 |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 18 067 / 20 741 | 51 / 49 µs | 231 / 216 µs | 10 491 / 10 074 | 82 / 92 µs | 297 / 305 µs |
| 8 | 42 387 / 37 099 | 59 / 69 µs | 489 / 570 µs | 19 280 / 21 340 | 347 / 339 µs | 1 331 / 946 µs |
| 32 | 47 707 / 50 241 | 54 / 53 µs | 378 / 378 µs | 18 872 / 20 068 | 1 578 / 1 488 µs | 4 603 / 4 146 µs |

### SQLite and async (same `all` run, `/tmp/bench2_all.txt`)

| Operation | Result |
| --- | --- |
| insert, transaction of 100 | 5 000 rows in 70 ms → **71 532 rows/s** |
| point lookup by primary key | 5 000 in 39 ms → **127 036/s** |
| indexed scan (`LIMIT 20`) | 6 scans → 42 660 scans/s |
| `count(*)` full scan | 378 M rows/s |
| async spawn + complete | 20 000 in 75 ms → **267 533 tasks/s** |
| async timer wakeups (2 ms sleeps) | 5 000 in 29 ms → 174 468/s |
| async shutdown | 25 000 completed, 0 cancelled, 1 ms |

### What changed and why the old numbers are not comparable

| Old behaviour | Artifact | Fix |
| --- | --- | --- |
| `with_workers(clients.max(2))` | "scaling curve" also scaled the server (32 clients = 32 workers on 2 vCPUs) | `--workers N` (default 4), independent of `--clients` |
| 50-request warm-up, then 71–239 ms runs | percentiles dominated by ramp-up | `--warmup-ms 300` + `--seconds 2`; runs under 250 ms are flagged |
| totals read immediately after load | `in_flight=1` in run A | poll to `in_flight == 0` (≤ 3 s), report `drain_ms`, `WARN` otherwise |
| no concurrency observation | in-flight concurrency unknowable | 5 ms sampling during load, `in_flight_peak` / `in_flight_mean` / `samples` |
| keep-alive died at the per-connection cap | `--seconds 1` produced `requests=8008 … elapsed_ms=143` (8 clients × 1001) | honour `Connection: close`, reconnect, count `reconnects` separately |

Conclusion for the concurrency model, decisions and the documented envelope:
[ADR-0018](../docs/decisions/ADR-0018-performance-and-concurrency.md). In one
sentence: thread-per-connection stays, is acceptable up to 32 keep-alive clients
per process on ≥ 2 vCPU (p99 < 0.6 ms), and connection-per-request should not be
used beyond ~8 clients.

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

Listed through the follow-up work; the documentation commit that carries §14 is
the tip of the branch.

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
f049134 docs(phase-08): do not name a self-referential head commit in the report
45aa66a fix(toolchain): keep the clippy allow valid on both 1.97 and 1.100
ba19bf4 test(runtime): run the two crate-level doc examples as integration tests
5b5ef46 feat(nexa-bench): steady-state sampling, quiescence and timed runs
7228214 ci: add the MSRV-floor 1.97 job and an explicit doc-test step
```

## 9. What works, what does not, and why

### Works (verified in this session)

* `cargo test --offline --workspace --lib --tests` → 468 passed, 0 failed.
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
| `epoll`/reactor-based async I/O | Out of budget for one phase; `nexa-async` is a scheduler and `nexa-net` is blocking with deadlines. A half-working reactor would have been worse than an honest thread pool — and `epoll` needs `libc`/`unsafe`, which the workspace restricts by policy. | ADR-0016 §1, **ADR-0019**, `ASYNC_MODEL.md` §"Scope of Async Runtime" |
| TLS inside the HTTP server | `nexa-tls` works but wiring OpenSSL into accept/read/write (partial reads, WANT_READ/WANT_WRITE, `shutdown_notify`) is its own milestone; the `tls` feature is reserved. Terminate at a proxy. | ADR-0016 §4, `SECURITY.md` |
| `derive(JsonCodec)` | No proc-macro dependency available offline; hand-written `ToJson`/`FromJson` instead. | ADR-0016 §2 |
| PostgreSQL connector | No server, no `libpq`, no network, no Docker. Writing it against a mock would falsify the acceptance criterion. | `DATABASE.md`, ADR-0016 §3 |
| Container packaging | No Docker daemon; a `Dockerfile` would be untested text. systemd unit + env file are generated and tested instead. | ADR-0016 §5 |
| Authentication / authorization / rate limiting / CORS / CSRF | Explicitly out of scope; documented as missing, with an operator checklist. | `SECURITY.md` |
| Allocation caps in the runtime ledger | Requires a custom global allocator; the ledger counts declared bytes only and the docs say so. | `RUNTIME_API.md` limits |
| Compiler-emitted async state machines executing on the Rust runtime | The compiler does not emit them yet (MIR lowering work); the C runtime is a helper set, not an async ABI. | `RUNTIME_API.md` |
| Doc-tests in this environment | The 1.97.0 installation has no `rustdoc`, so `cargo test --doc` cannot run here. The two Rust examples are mirrored as integration tests; CI runs the real doctests on 1.100.1. | this report §14 Q1.4, ADR-0017 |
| Verification on the pinned toolchain | Only 1.97.0 was installable here; `rust-toolchain.toml` pins 1.100.1. Policy, CI jobs and the lint fix are in place (ADR-0017); the first green run on 1.100.1 is still owed. | this report §14 Q1, ADR-0017 |
| Fuzzing | Only 8 adversarial payloads, no coverage-guided corpus. | `SECURITY.md` |

## 10. Sub-milestone status

| Milestone | Status | Commit | Tests |
| --- | --- | --- | --- |
| 8A Runtime core | **complete** | `864b0b0` | 37 |
| 8B Async runtime | **complete** | `2db389b` | 52 |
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
6. A first green CI run on the pinned toolchain (1.100.1), including
   `cargo test --workspace --doc`. Policy and jobs are defined in ADR-0017 and the
   item is tracked in
   [§ Carry-Over: First Green CI Run on Rust 1.100.1](#carry-over-first-green-ci-run-on-rust-11001);
   its resolution gate is Phase 12, not Phase 09.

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
./target/release/nexa-bench http --seconds 2 --clients 8 --workers 4
for c in 1 8 32; do ./target/release/nexa-bench http --seconds 2 --clients $c --workers 4; done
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
| ADR for the toolchain policy | `docs/decisions/ADR-0017-toolchain-policy.md` |
| ADR for performance and concurrency | `docs/decisions/ADR-0018-performance-and-concurrency.md` |
| ADR for the async I/O policy (scope of async) | `docs/decisions/ADR-0019-async-io-policy.md` |

**Final status: PASSED_WITH_DOCUMENTED_LIMITATIONS.**

## 14. Follow-up decisions (2026-12-17)

Two items from the first version of this report required an explicit decision
before Phase 09. Both are resolved below with evidence, and recorded as ADRs.

### Q1. Toolchain mismatch

**Decision:** `rust-toolchain.toml` stays pinned to **1.100.1** and is the source
of truth; `rust-version = "1.97"` is the MSRV floor the code must also satisfy;
CI runs both toolchains.

#### Q1.1 — Which toolchain is authoritative?

| Fact | Evidence |
| --- | --- |
| The pin is 1.100.1 | `rust-toolchain.toml`: `channel = "1.100.1"` |
| CI treats the pin as authority | `.github/workflows/ci.yml`, job `rust-toolchain-gate`, step *Verify pinned Rust toolchain*: `rustc --version \| grep -q "1.100.1"` |
| The workspace declares a lower floor | `Cargo.toml` → `[workspace.package] rust-version = "1.97"` |
| The sandbox had only 1.97.0 and could not fetch another | `rustc 1.97.0 (2d8144b78 2026-07-07)`, `rustup` toolchains absent; `rustc +1.100.1 --version` resolves to 1.97.0 because no rustup proxy exists |

So the source of truth is the repository pin (1.100.1); the sandbox is a
constrained environment, not a policy input. Lowering the pin to match it would
silently drop three releases of lints and checks (and the one lint that motivated
this question) and would make CI parity impossible.

#### Q1.2 — CI dual-toolchain strategy

Both requirements are satisfied by two jobs, committed in `7228214`:

* `rust-toolchain-gate` (**1.100.1**) keeps `cargo fmt --all -- --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`,
  and gains an explicit **`cargo test --workspace --doc`** step so doctests cannot
  be dropped by narrowing the step above to `--lib --tests`.
* `msrv-floor-1.97` (**1.97.0**, new) runs `cargo fmt --all -- --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace --lib --tests`.

Single toolchain rejected: 1.97-only loses doctests entirely (no `rustdoc`) and
contradicts the pin; 1.100-only discards the MSRV guarantee the manifest makes.

#### Q1.3 — The unknown lint

Current lines (before this follow-up), both annotated identically:

```rust
// compiler/nexa-build/src/lockfile.rs:386
    #[allow(clippy::chunks_exact_to_as_chunks)]
    for (i, byte) in hex.as_bytes().chunks_exact(2).enumerate() {

// compiler/nexa-codegen/src/sha256.rs:199
        #[allow(clippy::chunks_exact_to_as_chunks)]
        let mut chunks = data.chunks_exact(64);
```

Observed on 1.97.0 with the CI flags:

```text
$ cargo clippy --offline --workspace --all-targets -- -D warnings
error: unknown lint: `clippy::chunks_exact_to_as_chunks`
   --> compiler/nexa-codegen/src/sha256.rs:199:17
    = note: `-D unknown-lints` implied by `-D warnings`
    = help: to override `-D warnings` add `#[allow(unknown_lints)]`
```

So the allow is **not** harmless on 1.97.0 under `-D warnings` — it is a hard
error. It is correct on 1.100.1: in `rust-lang/rust` at tag `1.100.1`,
`src/tools/clippy/clippy_lints/src/methods/mod.rs:392` declares
`pub CHUNKS_EXACT_TO_AS_CHUNKS` (group `style`, so enabled by default) and
`src/tools/clippy/clippy_lints/src/methods/chunks_exact_to_as_chunks.rs`
implements it; `mod.rs:5378` calls it for `chunks_exact` with a constant argument,
which is exactly the two call sites above.

**Fix applied** (`45aa66a`): pair the allow with `#[allow(unknown_lints)]`, which
is what `rustc` itself recommends.

```rust
    #[allow(unknown_lints)] // not every supported toolchain knows this lint (MSRV 1.97)
    #[allow(clippy::chunks_exact_to_as_chunks)]
```

Result: `cargo clippy --offline --workspace --all-targets -- -D warnings` exits
**0** on 1.97.0 (verified in this session). On 1.100.1 the inner allow suppresses
the style lint and the outer one is a no-op. No `#[cfg_attr]` gate is used: Rust
has no stable version `cfg`, and `rustversion`-style macros are unavailable
offline.

#### Q1.4 — Doc-test carry-over

* **Command:** `cargo test --workspace --doc`, run in CI on 1.100.1.
* **Why it is a carry-over:** the 1.97.0 installation here has no `rustdoc`
  (`/tmp/arena-rust-installed/prefix/bin` contains `cargo`, `cargo-clippy`,
  `cargo-fmt`, `clippy-driver`, `rustc`, `rustfmt`), so the command cannot run in
  this workspace at all.
* **Inventory:** exactly **two** Rust doctests exist in workspace crates —
  `runtime/nexa-runtime-core/src/lib.rs:30-43` and
  `runtime/nexa-async/src/lib.rs:41-54`. All other fenced blocks in doc comments
  are tagged `text` (10), `toml` (3) or `nx` (1) and are not compiled.
* **Sub-milestones affected:** 8A and 8B only. 8C–8H contribute none.
* **Expected failures: none.** Both examples are mirrored verbatim as integration
  tests (`runtime/nexa-runtime-core/tests/doc_example.rs`,
  `runtime/nexa-async/tests/doc_example.rs`, commit `ba19bf4`) and both pass, so
  the doctests are expected to pass on 1.100.1. The mirrors fail first in this
  environment if an example stops compiling.

#### Q1.5 — ADR

[docs/decisions/ADR-0017-toolchain-policy.md](../docs/decisions/ADR-0017-toolchain-policy.md).

### Q2. Performance numbers and the concurrency model

**Decision:** keep thread-per-connection; treat the earlier benchmark numbers as
superseded by the methodology-fixed ones in §6.

#### Q2.1 — Does the async path become the default?

**No — there is no async I/O path to promote.** `nexa-async` is a task scheduler
with a timer driver; it contains **zero** OS readiness primitives
(`grep -rn "epoll\|kqueue\|readiness\|set_nonblocking" runtime/nexa-async/src/`,
excluding comments → 0 hits; the only `Poll::` uses are the `Future` trait), and
the only mention of a socket type in the crate is a doc comment in
`blocking.rs:4`. `nexa-net` is explicitly blocking with deadlines
(`runtime/nexa-net/src/lib.rs:16-18`), and says why: readiness needs
`epoll_create1`/`epoll_wait` through `libc`, i.e. `unsafe`, while the workspace
`forbid`s `unsafe_code` outside three audited crates (`nexa-tls`, `nexa-db`,
`nexa-platform/src/signals.rs`). Making "async" the default would run the same
blocking `read`/`write` calls inside an executor, adding a scheduler between the
socket and the syscall; building a real reactor is a policy change about the
`unsafe` allowlist, scheduled as a Phase 09 carry-over.

Documented envelope (measured, §6; 4 workers, 2 vCPU):

* **Acceptable:** keep-alive with ≤ 32 concurrent clients per process — p99
  0.33–0.41 ms, throughput ≈ 50 k req/s.
* **Acceptable with care:** connection-per-request at ≤ 8 clients (p99 < 1.4 ms).
* **Not acceptable:** connection-per-request beyond ~16 clients — throughput flat
  at ~19 k req/s while p50 grows to 1.5 ms and p99 to 4.6 ms, spent in
  `connect`/`accept`.
* **Unverified, no claim:** > 32 clients, > 4 workers, other hardware, 1 vCPU.
* **Latency SLO:** the sample service's p99 ≤ 250 ms is met with three orders of
  magnitude of margin at every measured point.

Alternatives considered: promote the async path (impossible without a reactor),
build the reactor now (out of phase scope; already a Phase 09 carry-over), and
unbounded thread-per-request (rejected: no admission control). The policy itself
— task-level concurrency only, all I/O blocking, and what would have to change —
is [ADR-0019](../docs/decisions/ADR-0019-async-io-policy.md).

#### Q2.2 — Benchmark methodology fix

Implemented in `tools/nexa-bench` (`5b5ef46`); the `in_flight=1` artifact cannot
recur because the totals are read only after quiescence:

| Change | Flag / behaviour | Effect |
| --- | --- | --- |
| server workers independent of clients | `--workers N` (default 4) | a sweep is a curve of one configuration |
| warm-up | `--warmup-ms 300`, printed with count | no ramp-up in the percentiles |
| steady-state sampling | 5 ms `ServerStats` polling after a 20 ms ramp guard, printed as `in_flight_peak` / `in_flight_mean` / `samples` | concurrency is observed, not inferred |
| quiescence before totals | poll `in_flight` every 2 ms up to 3 s, print `drain_ms`, `WARN` if non-zero | no race artifact |
| timed runs | `--seconds S`; flags runs < 250 ms and runs ending inside the ramp guard | a run length that means something |
| correct keep-alive accounting | honour `Connection: close`, reconnect, count `reconnects` separately | before: `--seconds 1` gave `requests=8008 … elapsed_ms=143` (8 clients × the 1000-request cap) |

Exact commands:

```sh
cargo build --release --offline -p nexa-bench
./target/release/nexa-bench http --seconds 2 --clients 8 --workers 4     # headline, repeat 3+
for c in 1 8 32; do ./target/release/nexa-bench http --seconds 2 --clients $c --workers 4; done
./target/release/nexa-bench all
```

#### Q2.3 — Reproducibility

| Item | Value |
| --- | --- |
| Hardware | Intel Xeon @ 2.60 GHz, **2 vCPU**, 3 940 MiB RAM (`nproc`, `/proc/cpuinfo`, `/proc/meminfo`) |
| OS / kernel | Linux 6.1.158+ x86_64 |
| Toolchain | rustc 1.97.0 (2d8144b78 2026-07-07), cargo 1.97.0; **not** the pinned 1.100.1 — see ADR-0017 |
| Build profile | `cargo build --release --offline -p nexa-bench` (numbers differ in debug) |
| Dependencies | SQLite 3.40.1 (`libsqlite3.so.0`), OpenSSL 3.0.20; no crates.io |
| Workload | HTTP: `GET /fast` → 200 JSON `{"n":1,"ok":true}`; keep-alive and connection-per-request; DB: 5 000 rows, transaction of 100; async: 20 000 tasks, 5 000 × 2 ms sleeps |
| Warm-up | 300 ms sequential requests before each measurement |
| Repetition | 6 runs for the headline configuration, 2 per point for the curve; median + range reported |
| Measurement tool | `nexa-bench` itself (in-process server, client threads, `Instant` per request), sampling `ServerStats` every 5 ms |
| Raw outputs | `/tmp/bench2_all.txt`, `/tmp/bench2_reps.txt`, `/tmp/bench2_reps2.txt`, `/tmp/bench2_sweep.txt` (reproducible from the commands above); summary in §6 |

#### Q2.4 — Real-database integration status

**PASSED (SQLite 3).** Command and result from this session:

```sh
$ cargo test --offline -p nexa-db --lib --tests
running 3 tests   … test result: ok. 3 passed
running 18 tests  … test result: ok. 18 passed
```

21 tests against real files and `:memory:` databases (CRUD, injection payloads
stored as data, constraint classification, transaction semantics, 64 KiB blob +
embedded NUL, statement reuse, open modes, migrations, 4-thread pool contention,
exhaustion, broken-connection recycling), committed in `1b64b08`. The sample
service additionally reopens its database file read-only after a real `SIGTERM`
(`backend/nexa-server/tests/api.rs`). PostgreSQL: **not implemented** — no
server, no `libpq`, no network, no Docker; recorded as a documented gap in
`docs/backend/DATABASE.md` and ADR-0016 §3, not as a mock.

#### Q2.5 — Sub-milestone status

| Milestone | Status | Commit | Evidence |
| --- | --- | --- | --- |
| 8A Runtime core | **COMPLETE** | `864b0b0` | 37 tests |
| 8B Async runtime | **COMPLETE** | `2db389b` | 52 tests |
| 8C Networking + TLS | **COMPLETE** | `346ffdb` | 13 + 10 tests |
| 8D Backend framework | **COMPLETE** | `5da9898` | 76 tests |
| 8E Database adapter | **COMPLETE** | `1b64b08` | 21 tests (real SQLite) |
| 8F Profiles + packaging | **COMPLETE** | `3535050` | 31 tests |
| 8G Sample application | **COMPLETE** | `8975f04` | 7 end-to-end tests |
| 8H Performance + reliability | **COMPLETE** | `c7cd7cb`, `577fedb`, `5b5ef46` | 7 reliability tests + harness |

No milestone is PARTIAL, BLOCKED or NOT STARTED. The capability gaps that remain
(reactor, TLS termination, PostgreSQL, container packaging, auth) are scope
decisions inside completed milestones, each with an owner document — listed in
§9 and ADR-0016.

#### Q2.6 — Phase 09 gate

**UNBLOCKED.** All eight sub-milestones are complete with code, passing tests and
commits; the two follow-up items are now recorded decisions rather than open
questions. Carried into Phase 09 (not prerequisites): reactor or a documented
decision to keep threads, TLS termination, a second database connector,
container packaging, compiler-emitted async state machines, and one CI run on
the pinned 1.100.1 including doctests (ADR-0017).

#### Q2.7 — ADR

[docs/decisions/ADR-0018-performance-and-concurrency.md](../docs/decisions/ADR-0018-performance-and-concurrency.md).
ADR-0016 §1 now points there for its numbers.

## Verification transcript (2026-12-17, paste of the recorded runs)

Run in this checkout, on the sandbox toolchain (`rustc 1.97.0`), from the
repository root.

```text
$ git log --oneline | grep -E "7228214|45aa66a|5b5ef46|ba19bf4"
7228214 ci: add the MSRV-floor 1.97 job and an explicit doc-test step
5b5ef46 feat(nexa-bench): steady-state sampling, quiescence and timed runs
ba19bf4 test(runtime): run the two crate-level doc examples as integration tests
45aa66a fix(toolchain): keep the clippy allow valid on both 1.97 and 1.100

$ ls docs/decisions/ADR-0017* docs/decisions/ADR-0018*
docs/decisions/ADR-0017-toolchain-policy.md
docs/decisions/ADR-0018-performance-and-concurrency.md

$ cargo test --workspace --lib --tests
   … (52 test binaries) …
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
exit: 0
# aggregate over all suites: suites=52 passed=468 failed=0

$ cargo test -p nexa-db --lib --tests
running 3 tests
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
running 18 tests
test result: ok. 18 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.24s
exit: 0

$ cargo clippy --workspace --all-targets -- -D warnings; echo "exit: $?"
warning: nexa-db@0.1.0: nexa-db: linking SQLite 3 from /usr/lib/x86_64-linux-gnu (libsqlite3.so.0, no headers needed)
warning: nexa-tls@0.1.0: nexa-tls: linking OpenSSL 3 from /usr/lib/x86_64-linux-gnu (no headers needed)
exit: 0
# the two `warning:` lines are `cargo:warning` notices from build scripts, not
# lint diagnostics; the clippy log contains no error and no lint warning.

$ cargo fmt --all -- --check; echo "exit: $?"
exit: 0
```

Two corrections to earlier statements in this report, made as a result of this
run:

* `docs/runtime/RUNTIME_API.md` and `docs/runtime/ASYNC_MODEL.md` carried stale
  per-crate test counts (36 and "27 + 24"). Corrected to 37 (21 lib + 15
  lifecycle + 1 doc-example mirror) and 27 + 25.
* The "async runtime" scope was only inferable from a bullet under "Limits".
  Both documents now open with an explicit **Scope of Async Runtime** section
  (see ADR-0019), so "8B complete" and "no async I/O" cannot be read as
  contradictory claims.

## Carry-Over: First Green CI Run on Rust 1.100.1

- **Status: OWED** — not blocked by Phase 09, and not a Phase 09 prerequisite.
- **Reason the sandbox cannot execute it:** no `rustup` (so the pinned channel
  cannot be installed), no network access to `static.rust-lang.org`, and no
  `rustdoc` in the 1.97.0 toolchain that is available here — `cargo test --doc`
  cannot run at all locally, and `rustc +1.100.1` resolves back to 1.97.0
  because there is no rustup proxy.
- **Required CI behaviour** (implemented in `.github/workflows/ci.yml`, commit
  `7228214`, extended with `cargo build --workspace`):
  * on **1.100.1** (`rust-toolchain-gate`): `cargo build --workspace`,
    `cargo fmt --all -- --check`,
    `cargo clippy --workspace --all-targets -- -D warnings`,
    `cargo test --workspace`, and the explicit
    `cargo test --workspace --doc` step;
  * on **1.97.0** (`msrv-floor-1.97`): `cargo fmt --all -- --check`,
    `cargo clippy --workspace --all-targets -- -D warnings`,
    `cargo test --workspace --lib --tests`.
- **Owner:** CI / release engineering.
- **Resolution gate:** before **Phase 12** release readiness, **not** before
  Phase 09. The local evidence that this is low-risk: the only 1.100.1-specific
  artefact is the `chunks_exact_to_as_chunks` lint (now suppressed on both ends),
  and the two doc-tests are mirrored as passing integration tests.
