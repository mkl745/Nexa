# Backend security boundary

Status: **implemented controls, unimplemented features, not security-reviewed.**
This document lists what the Phase 08 backend *does* enforce, what it does not
implement, and what an operator must add before exposing the service to an
untrusted network. A missing item here is not a bug report — it is the honest
scope statement.

## Threat model

In scope for Phase 08: a single-tenant service behind a proxy, on a trusted
network, handling non-sensitive data.

Out of scope: hostile multi-tenant isolation, untrusted plugins, secrets
management, compliance (PCI/GDPR-specific controls), and any guarantee about
availability under a determined attacker.

## Implemented controls

### HTTP framing (request smuggling and desync)

| Control | Where | Test |
| --- | --- | --- |
| `Transfer-Encoding` + `Content-Length` in one request → 400 | `nexa-http/src/server.rs` | `request_smuggling_attempts_are_refused` |
| only `chunked` accepted (others → 501) | same | unit test |
| obs-fold continuation lines refused | same | `rejects_line_folding_and_bad_header_names` |
| header names with space/control/non-ASCII refused | same | same |
| control characters in header values refused | same | unit test |
| conflicting duplicate `Content-Length` refused | same | unit test |
| request line 8 KiB / headers 32 KiB / 100 headers / body 1 MiB caps | `ServerConfig` | 413/414/431 tests |
| `HTTP/1.0` keep-alive only with an explicit `Connection: keep-alive` | same | unit test |
| second connection cannot reuse a body: bodies are fully consumed before the next request | same | keep-alive test |

### Response integrity

* `Content-Length` always set; `Connection` always explicit; `Date` always set.
* Header values containing CR/LF are **dropped** before serialisation (response
  splitting).
* `HEAD` sends headers only.
* Problem responses set `cache-control: no-store`.
* Internal detail never reaches the wire: `HttpError` keeps `public_message`
  (serialised as `detail`) and `internal_detail` (log only) apart. Verified by
  `error_responses_are_problem_json_and_leak_nothing`.

### Resource exhaustion

* Per-connection queue bound + worker bound; excess connections are refused and
  counted (`stats.rejected`).
* Per-request caps (line, headers, header count, body) and per-socket deadlines
  (`idle_timeout`, `read_timeout`, `write_timeout`), which is what stops
  slow-loris: a half-sent request is cut off and the worker returns to the pool.
* `max_requests_per_connection` caps connection reuse.
* Async runtime: `MAX_QUEUED_TASKS`, bounded channels, bounded blocking pool with
  a submit timeout.
* Database: bounded pool with an acquire timeout; `SQLITE_BUSY` is classified as
  retryable and surfaced as 503 instead of blocking forever.
* Verified by `runtime/nexa-http/tests/reliability.rs` (7 tests) and the fd/thread
  leak test (1000 requests, no descriptor or thread growth).

### Data handling

* **Parameterised SQL only.** No interpolation helper exists in `nexa-db`; a
  statement containing a second statement is rejected at `prepare`. Injection
  payloads are stored as data (test).
* Read-only connections refuse writes; a missing file is not created when
  `create_if_missing = false`.
* BLOBs are rendered as base64 objects, never lossily as text.
* `Secret` (in `nexa-http::config`) redacts `Debug`/`Display`; the profile
  configuration **rejects** credential-looking keys and points at the environment
  instead (`db.password` → error with guidance).
* Generated artifacts never inline secrets: the systemd unit contains no
  credentials and the environment file is written `0600`.
* Access logs record method, path, status, timing and peer — not headers, not
  bodies, not query values by default.

## Not implemented (explicit)

| Missing | Consequence |
| --- | --- |
| **TLS termination in the server** | Plaintext HTTP on the socket. `nexa-tls` exists and passes handshake tests but is not wired into `nexa-http`. Production/edge profiles refuse non-loopback plaintext binds, and packaging notes require a TLS-terminating proxy. |
| **Authentication** | Every endpoint is open. No sessions, no API keys, no OIDC/JWT. |
| **Authorization** | No roles, no ownership. `/api/notes/{id}` is readable by anyone who can reach the port. |
| **Rate limiting / quotas per client** | Only global concurrency bounds. |
| **CORS / CSRF** | No CORS headers are emitted, no CSRF tokens. A browser-facing deployment must add both. |
| **Input content validation beyond shape** | Lengths and numeric ranges only; no HTML/JSON injection filtering, no URL scheme allowlist. |
| **Audit log shipping / tamper evidence** | The `audit_log` table is ordinary SQLite rows. |
| **Password hashing / crypto primitives** | Deliberately absent: no custom crypto is written anywhere. When authentication is added it must use a reviewed library. |
| **Sandboxing** | The process runs with the privileges it was started with; the unit file sets `NoNewPrivileges`, `ProtectSystem=strict`, `ProtectHome`, `PrivateTmp` and `RestrictAddressFamilies`, but that is configuration, not enforcement by the server. |
| **Fuzzing / penetration testing** | The reliability suite feeds 8 hostile payloads; there is no coverage-guided fuzz corpus yet. |

## The two `unsafe` boundaries

| Crate | File | What it wraps | Review notes |
| --- | --- | --- | --- |
| `nexa-tls` | `src/sys.rs` + call sites in `src/lib.rs` | OpenSSL 3 (`SSL_CTX`, `SSL`, BIO-free fd handshake) | All pointers owned by one Rust value, freed once in `Drop`; no pointer escapes the crate; `SSL_get_verify_result` only consulted when verification was requested; macro traps documented (use `SSL_CTX_set_options`, not `SSL_CTX_ctrl`). |
| `nexa-db` | `src/ffi.rs` + `src/conn.rs` | SQLite 3 | Handle owned by `Connection`/`Statement` with `Drop`; TEXT/BLOB copied at bind time; result buffers copied before the next `step`; indices validated; no pointer escapes. |

Everything else in the backend is `#![forbid(unsafe_code)]` at crate level, except
`nexa-platform/src/signals.rs`, which calls `signal(2)`/`raise(3)`/`kill(2)` and
does nothing but atomic stores inside the handler.

## Operator checklist before exposure

1. Put a TLS-terminating proxy in front and keep `http.bind` on loopback (the
   `production` profile enforces the second half of this).
2. Add authentication and per-client rate limiting at the proxy or in a new
   middleware; do not invent either inside a handler.
3. Run as a dedicated unprivileged user with the shipped unit hardening; keep
   the database file on an encrypted volume if the data is sensitive.
4. Ship logs to a collector that enforces retention; do not log bodies or
   headers.
5. Treat `GET /api/stats` and `/api/notes/{id}/audit` as internal endpoints.

## Reporting

Not security-reviewed: there has been no external audit, no fuzzing campaign and
no formal threat-model review. Treat Phase 08 as a functional prototype with
defensive defaults, not as a hardened server.
