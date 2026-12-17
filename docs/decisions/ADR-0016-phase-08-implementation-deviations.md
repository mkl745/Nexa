# ADR-0016: Phase 08 implementation deviations from ADR-0011/ADR-0012

- **Status:** Accepted (documents reality, not intent)
- **Date:** 2026-12-17
- **Supersedes in part:** ADR-0012 (executor, JSON codec, SQLite wrapper, packaging)

## Context

ADR-0011 and ADR-0012 described the *target* architecture for the runtime and the
backend MVP: an `epoll` executor, compile-time `derive(JsonCodec)`, a
NIDL-generated SQLite wrapper, and a non-root `Dockerfile`. Phase 08 shipped a
working runtime and backend with a different set of trade-offs. This ADR records
what was actually built and why, so no later phase inherits a false premise.

The constraints that shaped the deviations: no crates.io (vendored/std-only),
no network at runtime, no container runtime in the environment, no `libpq`, and
a 2 vCPU sandbox with a hard budget for one phase.

## Decisions

### 1. No `epoll` reactor; blocking I/O on pooled threads

`nexa-async` is a task scheduler with a timer driver and a cancellation tree. It
does **not** poll socket readiness. `nexa-net` provides blocking sockets with
deadlines (`connect`/`read`/`write` timeouts), and `nexa-http` runs
accept → bounded queue → N worker threads.

* Why: a correct reactor plus HTTP framing plus SQLite plus profiles plus the
  sample service in one phase would have produced either a half-working reactor
  or no evidence at all. Blocking threads are simple enough to test exhaustively
  (`tests/reliability.rs`) and fast enough for the documented workload
  (median 53.3 k req/s keep-alive at 8 clients / 4 workers on 2 vCPUs; the
  measurement method and the full envelope are in
  [ADR-0018](ADR-0018-performance-and-concurrency.md), which supersedes the
  first set of numbers quoted in the Phase 08 report).
* Consequence: concurrency is bounded by thread count; a slow client occupies a
  worker until its deadline; `nexa-async` timers are used by handlers, not by
  socket I/O.

### 2. Hand-written `ToJson`/`FromJson` instead of `derive(JsonCodec)`

The JSON layer (`nexa-http::json`) is a hand-written parser/serializer with a
depth cap of 64, duplicate-key rejection, trailing-data rejection and lone
surrogate rejection. Serialisation goes through traits (`ToJson`/`FromJson`)
implemented by hand.

* Why: a proc-macro crate is a build-dependency this environment cannot fetch,
  and a macro that generates code nobody reviewed is not obviously better than
  explicit impls for a five-type sample service.
* Consequence: no `#[derive]` for JSON; adding a payload type costs ~20 lines.

### 3. Direct audited SQLite FFI instead of a NIDL-generated wrapper

`nexa-db` declares the SQLite C API itself (`src/ffi.rs`) with documented safety
invariants, exactly like `nexa-tls` does for OpenSSL.

* Why: NIDL describes the *Nexa-language* foreign interface. The backend crate is
  Rust-internal; routing it through generated bindings would add a code
  generator whose output is not exercised by the Phase 08 tests.
* Consequence: two audited `unsafe` boundaries exist (`nexa-tls`, `nexa-db`), each
  confined to one module. Both are listed in `docs/backend/SECURITY.md`.

### 4. TLS is implemented but not terminated by the HTTP server

`nexa-tls` completes real localhost handshakes (7 tests, TLS 1.3 enforcement,
untrusted-cert rejection, key/cert mismatch, 256 KiB payload). `nexa-http` does
not use it: the `tls` feature flag is reserved and the listener is plaintext.

* Why: integrating OpenSSL into the accept/read/write path correctly (partial
  reads, WANT_READ/WANT_WRITE, shutdown_notify) is a milestone of its own, and a
  half-integrated TLS path is worse than an explicit proxy boundary.
* Consequence: production deployments must terminate TLS in a proxy; the profile
  validator refuses plaintext HTTP off-loopback in `production`/`edge` and the
  packaging notes repeat the warning.

### 5. Packaging is a systemd unit plus an environment file

No container image is produced.

* Why: there is no Docker daemon in the environment, so a `Dockerfile` would be
  untested text. A unit file and an env file are generated, written to disk,
  inspected by tests (including the `0600` mode on the env file).
* Consequence: container packaging remains an explicit gap for a later phase.

## What did match the ADRs

* `SIGTERM`/`SIGINT` cooperative drain with a bounded grace window and a report
  (`ADR-0012` asked for graceful `SIGTERM` drain).
* Parameterised SQL only, WAL mode, bounded pool, transaction rollback on drop.
* `/healthz` and `/readyz`, with readiness probing the database.
* `Secret<T>` with redacted `Debug`/`Display`, and no credentials in files.
* Strict HTTP/1.1 parsing: size caps, timeouts, smuggling rejection, bounded
  concurrency.

## Alternatives considered

* **Ship a partial `epoll` reactor** (readiness registration only, no integration
  with the HTTP server): rejected — untested integration points are exactly the
  "false premise" this ADR exists to prevent.
* **Write a PostgreSQL client against a mock server**: rejected — it would make
  "real DB integration verified" untrue, which is worse than a documented gap.
* **Vendor a JSON proc-macro**: rejected — no crates.io, and vendoring an
  unauditable macro build step into a `forbid(unsafe_code)` workspace is a larger
  risk than 200 lines of explicit impls.
* **Emit a `Dockerfile` without a runtime**: rejected — untestable text is not
  packaging.

## Consequences

Positive: every claim in `reports/PHASE_08_REPORT.md` is backed by code that
runs. Negative: the executor/I/O model and the JSON macro are further from the
target architecture than the ADRs implied, and Phase 09 (or a later phase) must
schedule the reactor work and TLS integration explicitly rather than assuming
they exist.
