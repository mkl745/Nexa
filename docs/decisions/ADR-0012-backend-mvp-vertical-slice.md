# ADR-0012: First Backend Vertical Slice (HTTP/1.1 + SQLite Notes API)

- **Status:** Accepted
- **Date:** 2026-12-16

## Context

Building HTTP/2, HTTP/3, TLS, ORMs, Postgres pools, OAuth, Kafka queues, and GraphQL simultaneously in Phase 08 would stall MVP 3 indefinitely and hide foundational bugs in runtime I/O, framing, and FFI.

## Decision

Scope **MVP 3 (Phase 08)** to one complete, real, zero-external-infra vertical slice: a **single-binary HTTP/1.1 Notes/Tasks CRUD API** featuring:
- `nxr-async` Linux `epoll` executor + blocking pool offload for sync SQLite calls.
- Strict HTTP/1.1 parser (size caps, timeouts, smuggling rejection, concurrency limit).
- Radix-tree router + composable middleware (`request_id`, structured JSON logger, timeout, error boundary).
- Compile-time typed JSON codecs (`derive(JsonCodec)`, max depth 64, no reflection).
- **SQLite 3** via **MVP 2 NIDL** wrapper (WAL mode, parameterized queries only, bounded pool, closure-guarded transactions).
- Typed env config with `Secret<T>` redaction, `/healthz` + `/readyz`, graceful `SIGTERM` drain, non-root `Dockerfile`.

Defer PostgreSQL, HTTP/2/3, built-in TLS/ACME, Redis, persistent queues, ORM, and OAuth/JWT suites to Phase 12+.

## Alternatives Considered

- **PostgreSQL first:** Rejected for MVP 3 — requires external DB container during basic smoke testing; SQLite tests NIDL + C ABI + transactions completely offline! (PostgreSQL driver is the immediate next DB adapter after MVP 3.)
- **Mock in-memory HashMap DB only:** Rejected — fails to exercise real C ABI persistence, blocking offload, WAL locking, and transaction rollback.

## Consequences

- **Positive:** Fast, offline-testable, honest end-to-end backend proof exercising every core layer.
- **Negative:** Does not validate async native network DB wire protocol or TLS termination directly in MVP 3 (clearly documented as deferred; deploy behind TLS reverse proxy).
