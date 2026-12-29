# ADR-0018: Performance measurement methodology and the concurrency model

- **Status:** Accepted — **§1 (thread-per-connection as the only server model) is superseded by [ADR-0053](ADR-0053-async-reactor-tls-websocket.md) (13B; 2026-12-30, recorded via PD-28 / 13B-impl-5).** All other sections of this ADR stand unchanged, in particular §2 (measurement methodology). Thread-per-connection remains the default transport (PD-11/PD-19); ADR-0053 permits an opt-in reactor alongside it.
- **Date:** 2026-12-17
- **Related:** ADR-0011 (concurrency model), ADR-0012 (backend MVP),
  ADR-0016 (Phase 08 deviations, §1), ADR-0017 (toolchain policy),
  ADR-0019 (async I/O policy — the scope this envelope belongs to)
- **Amends:** ADR-0016 §1 (keeps the decision, replaces the numbers and adds the
  measurement method)

## Context

Phase 08 shipped a thread-per-connection HTTP server (`nexa-http`) and a task
scheduler (`nexa-async`) with no readiness reactor. The first benchmark report
had two weaknesses that this ADR fixes:

1. **The measurement method produced artifacts.** In one run the server line
   read `accepted=6458 completed=6457 in_flight=1`: the totals were read
   immediately after the load stopped, while a connection was still being
   accounted for.
2. **The concurrency "sweep" conflated two variables.** `bench_http` configured
   the server with `with_workers(options.clients.max(2))`, so measuring 32
   clients also meant a 32-thread server — on 2 vCPUs. The resulting curve was a
   curve of "clients and workers together", not of client concurrency.

A third artifact appeared only after the harness learned to run timed load: a
`--seconds 1` keep-alive run stopped after 143 ms with
`requests=8008 ok=8000 errors=8`, because the server closes a connection after
`max_requests_per_connection` (default **1000**, `runtime/nexa-http/src/config.rs:51`)
and the generator counted the closed connection as an error instead of
reconnecting. 8 clients × 1001 requests = 8008.

## §1 — Decision: keep thread-per-connection as the server model

There is **no async I/O path to promote**. `nexa-async` is a task scheduler: it
has zero OS readiness primitives (`grep` for
`epoll|kqueue|readiness|set_nonblocking`, excluding comments, returns **0**
hits in `runtime/nexa-async/src/`; the only `Poll::` uses are the `Future` trait).
The single mention of a socket type in the crate is a doc comment in
`blocking.rs:4`. `nexa-net` is deliberately blocking with deadlines
(`runtime/nexa-net/src/lib.rs:16-18`), and it records the second reason: a
readiness reactor needs raw `epoll_create1`/`epoll_wait` through `libc`, i.e.
`unsafe`, while `[workspace.lints.rust] unsafe_code = "forbid"` is allowed only in
`nexa-tls`, `nexa-db` and `nexa-platform/src/signals.rs`. Adding a reactor is
therefore a policy decision about the `unsafe` allowlist, not merely a time
budget — which is exactly why it belongs in an ADR rather than in a sprint. Consequently `nexa-http` keeps the
accept-loop + bounded-queue + N-worker design, and async handlers remain an
option (`ServerBuilder::runtime`, `server.rs:554`) rather than the transport.

### Alternatives considered

* **Make the "async path" the default.** Rejected as impossible today: without a
  reactor this would run the same blocking `read`/`write` calls on executor
  workers, adding a scheduler between the socket and the syscall and risking that
  one blocked task starves the others. It would look modern and be slower.
* **Build the reactor now and switch.** Rejected for this phase: it is the
  carry-over already recorded in ADR-0016 §1 and item 1 of the Phase 09 list; a
  half-integrated reactor cannot be benchmarked credibly.
* **Thread-per-request, no pool.** Rejected: unbounded threads under load;
  the bounded queue and worker pool are what make the reliability tests
  (`tests/reliability.rs`) meaningful.

### Documented limits (measured envelope, not a promise)

Measured on 2 vCPU / 3940 MiB (Intel Xeon @ 2.60 GHz), `--workers 4`,
keep-alive, 2 s runs:

| Concurrent clients | keep-alive rps | p50 | p99 | connection-per-request rps | p50 | p99 |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 18.1k / 20.7k | 51 / 49 µs | 231 / 216 µs | 10.5k / 10.1k | 82 / 92 µs | 297 / 305 µs |
| 8 | 42.4k / 37.1k | 59 / 69 µs | 489 / 570 µs | 19.3k / 21.3k | 347 / 339 µs | 1 331 / 946 µs |
| 32 | 47.7k / 50.2k | 54 / 53 µs | 378 / 378 µs | 18.9k / 20.1k | 1 578 / 1 488 µs | 4 603 / 4 146 µs |

Reading:

* **Acceptable:** keep-alive with ≤ 32 concurrent clients per process on ≥ 2
  vCPU, 4 workers — p99 stays under 0.6 ms and throughput saturates near
  50 k req/s. The documented latency SLO for the sample service (p99 ≤ 250 ms)
  is met with three orders of magnitude of margin.
* **Acceptable with care:** connection-per-request at ≤ 8 clients (p99 < 1.4 ms).
* **Not acceptable:** connection-per-request beyond ~16 clients — throughput is
  flat (~19 k req/s) while p50 latency grows to 1.5 ms and p99 to 4.6 ms, all of
  it spent in `connect`/`accept`, not in the handler. Behind a proxy that pools
  connections this never occurs.
* **Unverified:** anything above 32 clients, more than 4 workers, other hardware,
  or a single vCPU. No claim is made there.

## §2 — Decision: measurement methodology

The harness (`tools/nexa-bench`) now enforces, and the report must use:

1. **Warm-up before measuring** — sequential requests for `--warmup-ms`
   (default 300 ms), printed as `# http warmup requests=N elapsed_ms=M`.
2. **Server configuration fixed and independent of the client count** —
   `--workers N` (default 4); the client count is a load parameter only.
3. **Steady-state sampling** — while the client threads run, the main thread
   samples `ServerStats` every 5 ms after a 20 ms ramp-up guard, and reports
   `in_flight_peak`, `in_flight_mean` and `samples`. Concurrency is therefore an
   observation during the load, not a leftover after it.
4. **Quiescence before totals** — after the load, poll `in_flight` every 2 ms for
   up to 3 s, report `drain_ms`, and read the totals only then. If `in_flight` is
   still non-zero the harness prints `WARN` instead of a quietly wrong number.
5. **Timed runs** — `--seconds N` overrides the request count so a run lasts a
   fixed wall-clock time; runs under 250 ms are flagged as noise, and a run that
   ends inside the ramp-up guard says so.
6. **Repetition and spread** — at least 3 runs per configuration; report the
   median and the range, never a single cherry-picked value.
7. **Correct keep-alive accounting** — honour `Connection: close` and reconnect,
   counting `reconnects` separately from `errors`.

Exact commands (release build, from the repository root):

```sh
cargo build --release --offline -p nexa-bench

# headline configuration, 3+ repetitions
./target/release/nexa-bench http --seconds 2 --clients 8 --workers 4

# client-concurrency curve at a fixed server configuration
for c in 1 8 32; do ./target/release/nexa-bench http --seconds 2 --clients $c --workers 4; done

# everything (HTTP defaults + SQLite + async)
./target/release/nexa-bench all
```

## Evidence

* Before the fix, the report carried keep-alive 35 590 and 60 294 req/s from two
  `all` runs (±50 %), because each run lasted 71–180 ms and the server had a
  different worker count.
* After the fix, six 2 s runs at 8 clients / 4 workers: **51 161, 53 257,
  54 421, 48 874, 55 091, 54 908 req/s** (median 53.3 k, spread ±6 %), p50
  48–54 µs, p99 333–411 µs, `errors=0`, `in_flight=0` at quiescence in every run.
* New-connection in the same six runs: 22 897, 24 188, 20 990, 22 469, 17 408,
  17 947 req/s (median 21.7 k, ±16 %); p50 270–368 µs; p99 1.0–2.2 ms.
* The `in_flight=1` artifact does not reproduce: 11 runs, `in_flight=0`,
  `drain_ms=0` in all of them.
* Cross-invocation spread remains real (a sweep invocation measured 37–42 k for
  the same 8-client configuration), which is why the report prints the range.

## Revisit criteria

* The reactor from ADR-0016 §1 lands → re-run this benchmark matrix and compare
  like for like before changing any default.
* A target workload needs > 32 concurrent connections per process, or a single
  vCPU, or a p99 SLO below 1 ms at 32 clients.
* Keep-alive throughput saturates for reasons other than the worker count
  (measure `in_flight_mean` < workers while clients are still increasing).
* The measurement environment changes (more cores, different kernel, container
  CPU limits) → re-measure before quoting any number from this ADR.

## Consequences

* `reports/PHASE_08_REPORT.md` §6 is superseded by the tables above; the older
  numbers are kept only to show what the methodology fix changed.
* The sample service's operational envelope is now stated instead of implied.
* Phase 09 inherits a benchmark harness that cannot silently report a race or a
  sub-window peak, and a documented reason to keep the blocking model until a
  reactor is actually available.
