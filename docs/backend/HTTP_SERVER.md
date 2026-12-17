# HTTP server and backend framework

Status: **implemented** (`runtime/nexa-http`, 53 lib + 23 integration tests;
sample service `backend/nexa-server`, 7 integration tests). This document covers
what the server does, how a service is assembled, and where the model stops.

## Architecture

```text
accept thread ──► bounded connection queue ──► N worker threads
                                                   │
                                     middleware chain (FIFO)
                                                   │
                                            router ──► handler
```

* **Blocking I/O on pooled threads.** There is no readiness reactor; one worker
  serves one connection at a time. Concurrency is the worker count; the queue
  bounds pending connections and refuses more (the client sees a closed socket,
  and the refusal is counted in `stats.rejected`).
* **Buffered bodies.** Request and response bodies are fully buffered with hard
  caps. Streaming is not implemented.
* **Keep-alive** in both directions, HTTP/1.0 rules included, capped by
  `max_requests_per_connection`.
* **Graceful drain**: stop accepting, finish in-flight requests inside
  `shutdown_grace`, then join every thread and report `DrainReport { requests,
  in_flight, elapsed }` with `is_clean()`.

## Configuration (`ServerConfig`)

| Field | Default | Meaning |
| --- | --- | --- |
| `bind` | `127.0.0.1:8080` | listen address |
| `workers` | `clamp(cpus, 1, 64)` | connections served concurrently |
| `max_connections` | 256 | accepted-but-unfinished connections (queue + workers) |
| `max_requests_per_connection` | 1000 | requests before the connection is closed |
| `idle_timeout` | 10 s | keep-alive idle budget between requests |
| `read_timeout` | 15 s | per-read socket deadline (bounds slow-loris) |
| `write_timeout` | 15 s | per-write socket deadline |
| `max_request_line` | 8 KiB | request-line cap (414 above) |
| `max_header_bytes` | 32 KiB | total header cap (431 above) |
| `max_headers` | 100 | header count cap (431 above) |
| `max_body_bytes` | 1 MiB | body cap (413 above) |
| `shutdown_grace` | 5 s | drain budget |
| `access_log` | true | one structured record per request |
| `identify` | true | emit `Server: nexa-http/0.1` |

`nexa-platform` derives this from the deployment profile (see
[`../runtime/PROFILES.md`](../runtime/PROFILES.md)), so a service normally does
not build it by hand.

## Assembling a service

```rust
let mut router = Router::new();
router.get("/api/notes", |request: Request| { /* ... Response */ });
router.post_result("/api/notes", |request: Request| -> Result<Response, HttpError> {
    let body: Value = request.json()?;              // 400 on malformed JSON
    let mut validator = Validator::new();
    validator.required_text("title", body.get("title").and_then(Value::as_str).unwrap_or(""), 120);
    validator.finish()?;                            // 422 with field errors
    Ok(Response::created(&note_json))
});

let server = Server::builder(ServerConfig::default().with_bind("127.0.0.1:8080"))
    .router(router)
    .logger(Arc::new(JsonLogger::stderr()))
    .runtime(AsyncRuntime::new(AsyncConfig::default())?)   // only for async handlers
    .readiness(|| database_ok())
    .build()?
    .serve()?;                                      // RunningServer
let addr = server.local_addr();
let report = server.shutdown();
```

Router surface: `route/get/head/post/put/patch/delete` for infallible handlers,
`route_result/get_result/…` for `Result<Response, HttpError>`,
`route_async/get_async` for `async` handlers (driven with
`AsyncRuntime::block_on`; without a runtime they fail with a clear message
instead of hanging), `{id}` parameters and `*path` wildcards, `HEAD → GET`
fallback, and `405` with a correct `Allow` header.

Middleware is a FIFO stack of `Middleware` implementations plus closures:

```rust
stack.push(|request: Request, next: Next<'_>| {
    let mut response = next.run(request);
    response.headers.set("x-service", "notes");
    response
});
```

The builder appends `RequestIdLayer` (honours an inbound `x-request-id`) and
`AccessLog` after the user's layers, so the access log always sees the id.
`TimeoutLayer` is honest about its limits: it cannot preempt a running handler,
so it refuses already-exhausted requests and logs overruns instead of pretending
to interrupt them.

## Wire behaviour (what the parser accepts and refuses)

Accepted: request line `METHOD SP target SP HTTP/1.[01]`, origin-form targets,
`Content-Length` bodies, `chunked` bodies with trailers, keep-alive,
`HEAD`, and `Expect: 100-continue` is *not* supported (it is answered normally;
no `100 Continue` is sent).

Refused, with the status and reason recorded in the access/error log:

| Input | Result |
| --- | --- |
| `Transfer-Encoding` + `Content-Length` together | 400 (request smuggling) |
| `Transfer-Encoding: gzip` | 501 |
| obs-fold continuation line (`" X: 1"`) | 400 |
| header name with space/control/non-ASCII | 400 |
| control characters in a header value | 400 |
| duplicated conflicting `Content-Length` | 400 |
| body over `max_body_bytes` | 413 |
| request line over `max_request_line` | 414 |
| headers over the byte or count cap | 431 |
| `HTTP/2.0` / anything but 1.0 and 1.1 | 505 |
| lowercase or unknown method token | 400 (unknown *valid* methods → 405) |
| body on `GET`/`DELETE`/`HEAD` | 400 |
| read deadline exceeded mid-request | 408 + close |

Responses always carry `Content-Length`, `Date` (RFC 1123, computed without a
date library), an optional `Server` header and an explicit `Connection` header.
Header values containing CR/LF are dropped rather than written (response
splitting guard).

`HEAD` responses carry the headers a `GET` would produce — including its
`Content-Length` — and **no body bytes at all** (`write_response(.., head_only)`
skips the body; the client likewise never reads one). This is not cosmetic: a
body after a `HEAD` response desynchronises the next response on a keep-alive
connection. The test asserts the raw wire bytes end at `\r\n\r\n`.

## Errors: `problem+json`

`HttpError` renders RFC 7807-shaped bodies:

```json
{
  "type": "urn:nexa:error:validation_failed",
  "title": "Unprocessable Entity",
  "status": 422,
  "code": "validation_failed",
  "detail": "request validation failed",
  "errors": [{ "field": "title", "message": "must not be empty" }]
}
```

The struct keeps two strings apart: `public_message` (serialised as `detail`)
and `internal_detail` (logged, **never** serialised). `HttpError::internal(..)`
therefore cannot leak a database path or SQL fragment into a response.

## Logging

One JSON object per line (`JsonLogger`) or a text line (`TextLogger` in
`nexa-platform`). Events: `server_configured`, `http_request` (access log with
`request_id`, `method`, `path`, `status`, `duration_ms`, `request_bytes`,
`response_bytes`, `remote`, `user_agent`), `request_parse_error`,
`connection_rejected`, `accept_error`, `platform_starting`, `db_ready`,
`http_listening`, `platform_started`, `platform_stopping`, `http_stopped`,
`platform_stopped`. Levels: debug/info/warn/error. `redact_header` exists for
authorization-style headers when a service chooses to log them.

## The sample service (`backend/nexa-server`)

```sh
cargo run --offline -p nexa-server -- check-config --config backend/nexa-server/config/development.json
cargo run --offline -p nexa-server -- serve --config backend/nexa-server/config/development.json
```

| Endpoint | Behaviour |
| --- | --- |
| `GET /` | service description and endpoint index |
| `GET /healthz`, `GET /readyz` | platform-owned liveness/readiness (readyz probes SQLite) |
| `GET /api/notes?limit=&offset=&q=` | paginated list with `total`; `limit` 1..=100 |
| `POST /api/notes` | 201 + `Location`; 422 with field errors |
| `GET /api/notes/{id}` | 200 or 404 `note_not_found` |
| `PUT /api/notes/{id}` | optional `version` for optimistic concurrency; 409 carries the current note |
| `DELETE /api/notes/{id}` | 204 or 404 |
| `GET /api/notes/{id}/audit` | audit trail (created/updated) |
| `GET /api/stats` | totals, per-priority counts, pool counters, uptime |
| `POST /api/maintenance/purge` | `{"older_than_days": N}` |
| `GET /api/async/ping` | async handler that joins two timer sleeps |

Subcommands: `serve`, `migrate` (schema only, no listener), `check-config`,
`pack` (systemd unit + env file), `version`, `help`.

Verified by `backend/nexa-server/tests/api.rs`: the binary is spawned as a real
child process, the full flow runs over real sockets, `SIGTERM` produces a clean
exit with `drained=true`, and the database file is then reopened read-only to
prove the data survived.

## Limits

* **HTTP/1.1 only.** No HTTP/2, no WebSocket, no server-sent events, no
  `100-continue`, no trailers on requests beyond being skipped.
* **No TLS termination in the server.** `nexa-tls` exists and passes its
  handshake tests, but it is not yet wired into `nexa-http`; the `tls` feature
  flag is reserved and currently only documents the intent. Terminate TLS in a
  proxy.
* **No streaming and no compression.** Bodies are buffered; there is no gzip.
* **No request-body read-ahead for `Expect`**, no `Range` requests, no caching
  headers beyond `cache-control: no-store` on problem responses.
* **No routing priorities or regex routes.** First match wins in registration
  order; static segments beat parameters only by registration order.
* **Connection queue, not admission control.** Overload closes sockets; there is
  no `503` with `Retry-After` at accept time and no per-client rate limiting.
* **Bounded by threads, not by a reactor.** Measured envelope with 4 workers on
  2 vCPUs: keep-alive is fine up to 32 concurrent clients (p99 < 0.6 ms,
  ~50 k req/s); connection-per-request is only fine up to ~8 clients and degrades
  to p99 4.6 ms at 32 while throughput stays flat. Nothing above 32 clients is
  measured. See [ADR-0018](../decisions/ADR-0018-performance-and-concurrency.md).
* **Client is minimal**: one request per connection, no pooling, no redirects,
  no TLS. It exists for tests, health probes and benchmarks.
