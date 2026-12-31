# ADR-0054: TLS termination in `nexa-http` (system OpenSSL) — amendment to ADR-0053 (Phase 13, 13B-impl-2)

- **Status:** **Accepted for 13B-impl-2 scope only** (2026-12-28, owner decision per the 13B-impl-2 session brief; recorded via PD-20 in `docs/release/PHASE_13_DECISIONS.md`). **The acceptance covers exactly the 13B-impl-2 slice: TLS termination in `runtime/nexa-http` behind the `tls` feature, fail-closed startup, blocking-worker handshakes, and its e2e test gates. It does NOT accept or authorize 13B-impl-3…5** (HTTP reactor transport, WebSocket, 13B closure/supersession); each requires its own acceptance when (and if) commissioned.
- **Date:** 2026-12-28
- **Related:** [ADR-0053](ADR-0053-async-reactor-tls-websocket.md) (umbrella, **Accepted for 13B-impl-1 scope only** — extended in scope by this ADR for the TLS slice only), [ADR-0006](ADR-0006-runtime-profile-architecture.md) (TLS never re-implemented in-tree), [ADR-0016](ADR-0016-phase-08-implementation-deviations.md) §1 (TLS not terminated in-server in Phase 08 — this ADR supersedes that *for the `tls` feature only*), [ADR-0018](ADR-0018-performance-and-concurrency.md) §1 (blocking server model — unchanged), [PHASE_13_PLAN.md](../architecture/PHASE_13_PLAN.md) §5.13B (normative scope).
- **Design document:** `docs/architecture/PHASE_13_13B_DESIGN.md` §4 (TLS termination design — normative for this slice). Design-report companion: `reports/PHASE_13_13B_DESIGN_REPORT.md`.
- **Report:** `reports/PHASE_13_13B_IMPL_2_REPORT.md`.

## Context

Plan §5.13B requirement 2 (restated): **TLS termination in the HTTP server**
(system OpenSSL boundary **as today**; SNI / hostname verification on by
default; no certificate file pathing beyond explicit config; min TLS 1.2,
no fallback).

The 2026-12-28 13B-impl-2 commission assigns this slice as this session's
"13B-impl-2". The design's sub-milestone table (§8) numbers the same work
"13B-impl-3" and notes the two are **order-independent** and both precede
WebSocket; numbering differs, the work does not. The reactor-feature slice
(design §8 "13B-impl-2": `TransportKind`/`with_transport`) is **not**
implemented by this session and remains unauthorized.

`runtime/nexa-tls` already provides the complete server-side surface on the
system OpenSSL 3 boundary: `ServerConfig` (`cert_chain`, `private_key`,
`min_version`, `require_client_cert`/`client_ca`), `TlsAcceptor::accept`,
`TlsStream` (`Read`/`Write`/`Transport`), a fail-closed `Unavailable` stub
when the host has no OpenSSL 3, and loopback handshake tests with throwaway
CLI-generated certificates. The HTTP crate is `#![forbid(unsafe_code)]` and
currently never references `nexa-tls` (the `tls` feature exists but has no
code behind it).

## Decision (Accepted for 13B-impl-2 scope only)

1. **TLS terminates in `nexa-http`** on accepted sockets, on **blocking
   workers** — never on the acceptor path, never on the reactor path. The
   handshake is bounded by the existing socket deadlines (`read_timeout` /
   `write_timeout` are applied to the TCP stream *before* `SSL_accept`);
   a stalled handshake is a slow connection under the same queue and
   backpressure rules as any other.
2. **Configuration surface** (explicit, bounded, no discovery):
   `ServerBuilder::with_tls(TlsServerConfig { cert_chain, private_key,
   min_version, client_auth })`, available only with the `tls` feature.
   - `min_version` floor is **TLS 1.2** and cannot be lowered (the
     `TlsVersion` enum has no weaker variant; `Tls12` is the default).
   - `client_auth: Option<PathBuf>` loads a CA bundle, requires and
     verifies client certificates (mTLS). Absent ⇒ server-only TLS.
   - No ALPN, no session tickets, no keylog, no resumption knobs, no
     multi-cert SNI routing (single static certificate; client SNI is
     accepted and otherwise ignored), no certificate file pathing beyond
     the explicit config paths. `insecure()` remains confined to
     `nexa-tls` client-side test constructors; the server path has none.
3. **Fail-closed startup.** `TlsAcceptor::new` runs at `ServerBuilder::build`
   (before any socket is bound). Failure — missing OpenSSL 3
   (`TlsError::Unavailable`), missing/unreadable cert or key, mismatched
   cert/key, unreadable client CA — aborts the build with an error. There
   is **no plaintext fallback**, ever. A `with_tls` misconfiguration can
   never silently degrade to HTTP.
4. **No new unsafe sites.** The decision carries **PD-20 (0 new sites;
   inventory stays at 97 sites / 37 crates)**. The entire FFI surface used
   by this slice (`TlsAcceptor::new`, `accept`, `TlsStream:
   Read+Write+Transport`, `ServerConfig` mTLS fields) is nexa-tls's
   existing, already-inventoried boundary (48 sites: 42 `unsafe_block`,
   2 `extern_c`, 1 `unsafe_fn`, 3 `unsafe_impl` — all classified
   `justified`/`bounded`, all `accepted`, zero `unbounded`). No new
   `sys.rs` declarations, no new extern block, no new `unsafe` block is
   introduced by this slice; `nexa-http` remains `#![forbid(unsafe_code)]`.
   Any discovery requiring even one new unsafe site ⇒ **STOP → BLOCKED**
   with exact enumeration and an owner question (PD-18 pattern).
5. **PD-2/PD-11/PD-14 preserved.** The FFI stays a documented C-layer
   exception inside `nexa-tls` (PD-2 wording preserved); no frozen-stage
   touch (PD-11); no PD-14 trigger is created or modified (F-12D-04
   remains Medium). PD-3 disposition accounting for this slice is "no new
   sites" (PD-20); the 97-site baseline is re-verified, not extended.
6. **`SECURITY_REVIEW.md` untouched in this step.** Its boundary-table row
   update ("HTTP / net / TLS") is explicitly deferred to the 13B-impl-5
   closure gate per design §4.2 / §8; this ADR does not edit it.
7. **Reactor remains opt-in and unrelated.** Nothing in this slice touches
   transport selection, `TransportKind`, or the blocking default
   (PD-19 preserved). Thread-per-connection remains the only wired
   transport.
8. **No WebSocket scope.** The `ws` feature does not exist yet; RFC 6455
   work is 13B-impl-3/4 territory and is not authorized here.

## Consequences

- The HTTP server gains real TLS termination with zero unsafe growth and
  zero new dependencies (system OpenSSL is a host library, not a crates.io
  dep — PD-7 untouched; `Cargo.lock` delta is nil or a member-only entry).
- Handshake failure policy: the connection is dropped, a structured
  `tls_handshake_failed` warning is logged (no key material; the OpenSSL
  error string contains no secrets), `tls_handshake_errors` increments,
  and the worker continues serving other connections. The server never
  emits a plaintext HTTP response on a TLS socket.
- CI does not enable the `tls` feature for `nexa-http` (workspace-wide
  feature flags are unchanged), so the new e2e TLS tests are executed in
  the commissioned session only; they are compiled and run locally and
  recorded in the report. Enabling them in CI is an explicit owner call
  (workflow change), deliberately not taken here.
- The plaintext path is byte-for-byte unchanged (feature-gated additions
  only; `ConnectionJob::Plain` behaves identically to the previous boxed
  transport).
- SNI on the server remains a documented non-feature (static cert);
  client-side hostname verification in nexa-tls stays on for outbound
  callers.

## Explicitly rejected / out of scope

- Vendored `rustls` + `ring` (PD-16, rejected for 13B).
- TLS on the reactor path; reactor-resident TLS records (design §10,
  not supported, not claimed).
- ALPN, HTTP/2 over TLS, session resumption, ticket keys, OCSP stapling,
  certificate hot reload, multi-cert SNI routing — all out of scope.
- Touching `SECURITY_REVIEW.md`, the RC tag, the recovery branch, or any
  OPEN OQ; all remain as recorded.

## PD bookkeeping

PD-20 (this ADR and the cap): `docs/release/PHASE_13_DECISIONS.md`.
ADR-0053 remains Accepted for 13B-impl-1 scope only; this ADR extends
ADR-0053's authorization to the TLS slice **for 13B-impl-2 only**.
13B-impl-3 (HTTP reactor transport), 13B-impl-4 (WebSocket), and
13B-impl-5 (closure) are **not** authorized by this record.
