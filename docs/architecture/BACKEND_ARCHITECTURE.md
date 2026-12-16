# Backend Framework Architecture

> **Document Status:** Phase 01 Baseline (2026-12-16)  
> **Covers:** Workstream 9 (Backend Architecture) & First Backend Vertical Slice.  
> **Related ADR:** [ADR-0012](../decisions/ADR-0012-backend-mvp-vertical-slice.md).

---

## 1. Design Philosophy

`nxr-server` provides a lean, batteries-curated, native HTTP/API toolkit — **no giant reflection-heavy framework** and **no mandatory ORM**. Compile-time code generation (`derive(JsonCodec)`) and explicit middleware composition keep binaries small, cold start fast, and behavior easy for humans and AI agents to trace.

---

## 2. Subsystem Scope & Dependency Map

| Capability | MVP 3 Vertical Slice (Phase 08) | Deferred / Phase 12+ | Key Dependencies & Risks |
|---|---|---|---|
| **HTTP & Networking** | **HTTP/1.1** server (`epoll`), keep-alive, chunked transfer, strict `Content-Length`/`TE` validation, header/body size caps, read/write/idle timeouts, concurrency semaphore | HTTP/2, HTTP/3 (QUIC), WebSockets (upgrade needed for Preview Web Viewer on local loopback), built-in TLS/ACME (run behind TLS proxy in MVP 3) | Request smuggling, slowloris, OOM via unbounded bodies — fuzz HTTP parser! |
| **Routing & Middleware** | **Radix-tree router** (path params `:id`, wildcards, method match, auto 405/404), typed composable middleware chain (`request_id`, `logger`, `error_boundary`, `timeout`, `cors` opt-in) | OpenAPI 3.1 schema export generated from typed route signatures | Keep middleware allocation-free / static dispatch where possible |
| **Serialization** | **Compile-time typed JSON codec** (`derive(JsonCodec)`) with max nesting depth (64), strict UTF-8, duplicate-key rejection | MessagePack, CBOR, Protobuf | Zero polymorphic deserialization; safe against stack overflow |
| **Database Drivers** | **SQLite 3** via MVP 2 NIDL C ABI wrapper (WAL mode, busy timeout, parameterized queries ONLY) | **PostgreSQL** native wire protocol (v3) or `libpq` NIDL; MySQL later | Raw SQL string interpolation forbidden in safe API; require `?`/`$1` bind params |
| **Connection Pools** | Bounded single-writer / N-reader pool wrapper for SQLite (pool size limit + checkout timeout + health check) | Full async Postgres pool with prepared statement cache, backoff, idle eviction | Pool exhaustion deadlocks under slow queries → enforce acquire timeout |
| **Transactions** | Explicit closure/guard API: `db.tx(|tx| { ... })` — auto-COMMIT on `Ok`, auto-ROLLBACK on `Err` or drop/panic | Savepoints, distributed sagas (explicitly non-core) | Prevent accidental dropped-without-rollback leaks |
| **AuthN / AuthZ** | Minimal helpers only: constant-time byte compare, bearer token extraction hook, Argon2id/CSPRNG via vetted C lib (`libsodium`/OpenSSL) **or deferred behind proxy** | OAuth2/OIDC client, JWT/JWK verification (audited lib), RBAC policy engine | **Never roll custom crypto or JWT parsers!** |
| **Caching** | Explicit in-memory bounded LRU/TTL cache interface (`Send + Sync`, memory-capped) | Redis/Valkey client driver | Cache stampede / unbounded growth if TTL-only |
| **Background Jobs & Queues** | Simple in-process bounded channel worker pool tied to `TaskScope` graceful shutdown | Persistent DB-backed job queue, NATS/Kafka/RabbitMQ adapters | In-process jobs lost on crash — document explicitly! |
| **Observability** | Structured JSON request logs (method, route template, status, latency ms, `request_id`), `/healthz` (liveness) & `/readyz` (DB ping), basic Prometheus text counter hook | Full OpenTelemetry OTLP exporter (traces + histograms + exemplars) | Avoid high-cardinality raw paths in metric labels (use route template!) |
| **Config & Secrets** | Typed struct loaded from env vars + optional TOML file, validated at startup (fail fast!), **`Secret<T>`** wrapper redacts in `Debug`/`Display`/logs | Vault/KMS secret provider plugins | Never commit `.env` or print secret values on parse errors |
| **Deployment** | Multi-stage minimal `Dockerfile` (non-root UID `65532`, read-only rootfs compatible), `SIGTERM`/`SIGINT` drain with bounded grace period | Helm charts, systemd units, serverless adapters, musl static image | Drain in-flight requests cleanly before closing DB pool |

---

## 3. Request Lifecycle Diagram

```text
TCP Accept (concurrency permit)
   │
   ▼  (strict header timeout + size cap, e.g. 16 KiB)
HTTP/1.1 Parser ──(malformed/smuggle)──> 400 Bad Request / Close
   │
   ▼
Middleware Chain:
  [RequestId] → [AccessLog] → [Timeout/CancelToken] → [ErrorBoundary]
   │
   ▼
Radix Router ──(no match)──> 404 / 405
   │
   ▼
Typed Handler: fn create_note(ctx: AppCtx, body: Json<NewNote>) -> Result<Json<Note>, ApiError>
   │  • JSON decode w/ max depth 64 & body cap (e.g. 1 MiB)
   │  • SQLite parameterized query via `tx` guard (offloaded to blocking pool if sync C call)
   ▼
ApiError -> HTTP status + safe JSON envelope (internal details logged w/ request_id, NEVER leaked)
   │
   ▼
HTTP Response Flush → Structured Access Log (status, bytes, duration_us, request_id)
```

---

## 4. Chosen First Backend Vertical Slice (MVP 3, Phase 08)

**Reference Application:** **Notes/Tasks CRUD API** (`examples/backend_notes/`).

- `GET /healthz` → `200 { "status": "ok" }`
- `GET /readyz` → verifies SQLite `SELECT 1`
- `POST /v1/tasks` → validates typed JSON payload, inserts via parameterized query, returns `201`
- `GET /v1/tasks` → paginated list (`limit` capped ≤ 100)
- `GET /v1/tasks/:id` → `200` or `404`
- `PATCH /v1/tasks/:id` → transactionally updates fields
- `DELETE /v1/tasks/:id` → `204` or `404`

**Why this slice?** It exercises **every** core backend boundary (HTTP framing, routing, middleware, JSON codecs, error mapping, config/secrets, NIDL-wrapped SQLite C ABI, transactions, blocking-pool offload, structured logging, graceful shutdown, Docker packaging) with zero external infrastructure dependencies (runs offline in CI and `HW-DEV-LOW`!).

**Mandatory MVP 3 Tests:** CRUD lifecycle, invalid JSON (`400`), oversized body (`413`), SQLi payload stored literally as text (not executed), concurrent request isolation, `SIGTERM` drains an in-flight delayed request cleanly, secret redaction in error logs, measured load test with honest p50/p95/p99 & RSS.

---

## 5. Security Boundary Notes

- **Blocking SQLite/C calls** MUST run on `nxr-async`'s blocking pool, never inside an `epoll` reactor thread.
- **SQLite PRAGMAs** enforced at init: `PRAGMA foreign_keys = ON;`, `PRAGMA journal_mode = WAL;`, `PRAGMA busy_timeout = 5000;`.
- **No default CORS `*`**, no stack traces in HTTP 500 responses, explicit `X-Content-Type-Options: nosniff`.
