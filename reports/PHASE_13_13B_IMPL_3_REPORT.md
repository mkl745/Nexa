# Phase 13B-impl-3 Report — WebSocket (RFC 6455 minimal) — **COMPLETE (continued after PD-25)**

- **Date:** 2026-12-29 (continuation session; original BLOCKED report dated 2026-12-28)
- **Branch:** `arena/7debe82d-nexa`
- **PR:** #49 (open; merge = owner; never merged here)
- **Commission:** 13B-impl-3 (brief 2026-12-28, continuation 2026-12-28/29).
  Design-normative: `docs/architecture/PHASE_13_13B_DESIGN.md` §5 (+ §8
  feature column, §10 non-claims). Plan-normative:
  `docs/architecture/PHASE_13_PLAN.md` §5.13B requirement 3. ADR-0053
  (umbrella; WS slice; **decision 7 amended 2026-12-28 per PD-25**).
- **Status: COMPLETE — the slice is implemented and verified locally.**
  CI is not claimed for the feature (PD-21): the `ws` feature is **not
  enabled in any workflow** and lands in impl-5.
- **Continuation vs rewrite (per the commission):** this report is a
  **full rewrite**. The original BLOCKED phase is preserved verbatim as
  **Appendix A** so no detail from it is lost. The rewrite was chosen
  because the status, the inventory story, the commit record and the
  handoff all changed materially; an append-only continuation would have
  left the head two narrative states deep.

> **Numbering binding (carried):** the design §8 table's "13B-impl-4"
> (WebSocket minimal server) is this commission's 13B-impl-3; the WS row
> in the plan/design sequence is implemented here. Nothing else from
> impl-4/impl-5 was started.

---

## 0. Erratum requiring owner visibility — design §5.2 magic GUID

Design §5.2 (and the BLOCKED report's §5 quote of it) spell the accept
GUID as `258EAFA5-E914-47DA-95CA-5AB5A6C58437`. **RFC 6455 §1.3 defines
`258EAFA5-E914-47DA-95CA-C5AB0DC85B11`**, and only that value reproduces
the RFC's worked example (`Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==`
→ `Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=`). Verified this
session against two independent implementations (`printf … | sha1sum`,
python3 `hashlib`/`base64`), both reproducing the RFC value exactly;
the design value reproduces neither. A literal implementation of the
design constant would emit `Sec-WebSocket-Accept` values no conforming
client accepts — the §5.6 "101 happy path" gate would be impossible to
satisfy.

**What landed:** the RFC 6455 §1.3 constant, in
`runtime/nexa-http/src/ws/mod.rs` (`WS_ACCEPT_GUID`), with a code comment
and this section recording the discrepancy verbatim. The e2e test
`handshake_101_with_rfc_accept_then_echo_roundtrip_and_close` drives the
fixed RFC key through a real TCP upgrade and asserts the exact header
`Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=`.

**What did not happen:** the design document itself was **not edited**.
Design is owner-normative; correcting it is a one-line erratum for the
owner to ratify (suggested: post-merge erratum note in
`PHASE_13_13B_DESIGN.md` §5.2, or ride 13B-impl-5's docs reconciliation).
Until then the code comment and this section are the record. Owner, if
you would rather block on this, say so — the fix is a two-line diff.

## 1. Continuation: blocker resolved before implementation started

The BLOCKED report (Appendix A) enumerates the conflict (PD-22 zero-new
unsafe cap vs ADR-0053 decision 7's "system OpenSSL EVP SHA-1 ≤ 2 bounded
externs" vehicle, later found to have no symbols at all in
`nexa-tls::sys`). The owner answered with **PD-25 (option (ii))** —
recorded 2026-12-28 in commit `7459adb` (`docs/release/PHASE_13_DECISIONS.md`):

- Minimal **in-tree safe-Rust SHA-1** in `runtime/nexa-http`, `ws`
  feature only, FIPS 180-4 vectors, for the `Sec-WebSocket-Accept`
  nonce mixer **only**. No other in-tree cryptography without a separate
  ADR + owner sign-off (scoped exception; revisit criteria recorded).
- WS over plain TCP must work with **no OpenSSL linked**.
- Zero new unsafe sites; inventory stays **97/37**; feature named `ws`
  (PD-23); no new crates (PD-7); `Cargo.lock` untouched.

ADR-0053 decision 7 (and its status line; the decisions index row) were
amended the same day in `1699bd4` to record the PD-25 vehicle,
scope-limited to the WS handshake hash.

## 2. Pre-conditions of the implementation phase

### 2.1 Drift recovery (incident #6, 2026-12-29)

Same external `.git`-rollback class as incidents #1–#5. At continuation
start, HEAD was `15229c3` with 62 modified + 101 untracked paths.
Recovery playbook applied unchanged: backup → byte-compare all 163 paths
against `origin/arena/7debe82d-nexa` (**all identical, zero
CONTENT-DIFFERS**) → `git reset --hard origin/arena/7debe82d-nexa` →
clean `678740c`. Backup: `/tmp/nexa-13b3c-backup/drift6.patch`
(366,686 B, volatile — not durable). No force-push, ever.

### 2.2 Baseline verification (exact match)

At clean `678740c` (before any change):

| Metric | Result |
|---|---|
| Rust 1.100.1 workspace tests (with RUSTFLAGS/RUSTDOCFLAGS bfd recipe) | 170 targets / **1360 passed / 0 failed** — exact match to the impl-2 report |
| `tools/security/unsafe_inventory.py --check` | **green — 97 sites / 37 crates** |
| Frozen parser/sema/HIR diff | empty |
| `Cargo.lock` | untouched |

(An earlier continuation command run without `RUSTDOCFLAGS` failed one
`nexa-async` doctest with a self-contained-linker error — an environment
flag omission, not a regression: re-running with the documented two-flag
recipe gave EXIT=0 and the exact-match counts above. Recorded for
completeness; `/tmp/13b3c-baseline.log` vs `/tmp/13b3c-after2.log`.)

## 3. Step commits (implementation phase)

1. `7459adb` — **PD-25 recorded** (docs-only). Pushed.
2. `1699bd4` — **ADR-0053 decision 7 amended** per PD-25 (+ status line,
   + decisions index row). Pushed.
3. `da35526` — **implementation**: `ws` feature; in-tree safe-Rust
   SHA-1; base64; handshake; frame codec; close semantics; worker-path
   integration; unit + e2e tests. Pushed.
4. This report (final commit of the commission).

No other files touched; frozen parser/sema/HIR untouched; MIR untouched;
impl-2 TLS code untouched (PD-24); workflows untouched (PD-21).

## 4. What was implemented (`da35526`)

**Crate/feature.** `runtime/nexa-http` stays `#![forbid(unsafe_code)]`.
New opt-in feature **`ws = []`** (orthogonal to `tls`;
`--features tls,ws` composition verified to compile). Default behavior
untouched: with the feature off, the tree is byte-identical to pre-impl
plus one empty, `#[cfg(feature = "ws")]`-gated test target.

**Modules.** `src/ws/sha1.rs` (FIPS 180-4 SHA-1, safe Rust, `pub(crate)`,
one-shot; vectors: empty, `abc`, the 56-byte two-padding-block edge, and
the one-million-`a` multi-block vector). `src/ws/mod.rs`:
strict base64 (RFC 4648; canonical-padding enforced; roundtrip property
test over all lengths 0–256 plus RFC vectors), handshake validation,
frame codec, `WsSession`, and the worker-path `takeover`. `Router::get_ws`
(`pub`, feature-gated) registers per-route WS endpoints; WS routes are
not counted in `Router::len()`; `patterns()` lists them as `WS <pattern>`.

**Handshake (design §5.2).** `GET` + HTTP/1.1 required (else 403), at
least one WS-specific header (upgrade intent) else **403 non-upgrade to a
WS route**; otherwise every field violation is **400** (`Upgrade` must be
`websocket`; `Connection` must carry the `upgrade` token, case-insensitive;
`Sec-WebSocket-Key` exactly one header, strict base64, exactly 16 bytes;
`Sec-WebSocket-Version` exactly `13`; `Host` required; upgrade body
rejected; duplicate `Sec-WebSocket-Key` rejected). **Origin fail-closed**:
no configured allow-list ⇒ 403 (even with a valid upgrade); explicit
`["*"]` opts out; exact-match entries otherwise. **Extensions ignored**.
**Subprotocol: static intersect only** — the client token is echoed iff it
is a valid RFC 7230 token present in the route's static list (server-list
order); no match ⇒ header omitted (101), or **400** when the route sets
`require_protocol`; no client value outside the static list is ever
echoed. Success: `101 Switching Protocols`, `Upgrade: websocket`,
`Connection: Upgrade`, `Sec-WebSocket-Accept`, optional
`Sec-WebSocket-Protocol`, `Date`, and `Server: nexa-http/0.1` only under
the existing `identify` config. Never a `Content-Length` on the 101.

**Frame codec (design §5.3).** Opcodes `0x0/0x1/0x2/0x8/0x9/0xA`; any
other opcode ⇒ close `1002`. RSV bits non-zero ⇒ `1002`. **Client→server
frames must be masked** ⇒ otherwise `1002`. Server→client frames
unmasked. Control frames: payload ≤ 125, never fragmented, else `1002`.
Caps: `max_frame_bytes` default **256 KiB**, `max_message_bytes` default
**1 MiB** (both via `WsConfig`), exceeded ⇒ close `1009` (declared lengths
checked before allocation; a declared frame larger than the cap is
rejected without reading the payload — e2e-verified). Reassembled text
validated as UTF-8 ⇒ failure close `1007` (close reasons likewise).
Fragmentation reassembled with interleaved control frames allowed; a new
data frame while a fragmented message is open ⇒ `1002`; continuation
without an open message ⇒ `1002`. Unknown/unsupported ⇒ close, never
panic, raw payloads never logged. Read path chunks never exceed the
`BufReader` capacity, so a read-deadline poll never abandons a partial
frame mid-read.

**Close semantics (design §5.4).** Receiving close echoes the peer code
(or `1000` if none) with the same ≤ 123-byte reason; one-byte close
payloads ⇒ `1002`; peer codes outside the RFC 6455 §7.4.1 on-wire set
(1000–1003, 1007–1014, 3000–4999) ⇒ `1002` — which forbids 1004, 1005,
1006, 1015, 1016–2999 and everything ≥ 5000/< 1000; **`1005`/`1006`/`1015`
are never emitted by this code**; `1006` is unrepresentable (it is never a
close-frame code here). `1001 going away` is sent to in-flight WS
sessions during a graceful shutdown drain — observable only via
transports honoring read deadlines (plain TCP; **not** `TlsStream`;
documented limitation, not silently claimed). Ping is answered with an
echoing pong automatically; no automatic pings are sent (application
opt-in only). Backpressure = the existing bounded connection queue
(unchanged); a WS connection pins its worker until the peer closes, like
any thread-per-connection client.

**Counters.** `requests` increments only for upgrades that reach the
session (101) — handshake rejections, like parse failures, count
nowhere (logged as `ws_upgrade_rejected` instead). No new counter kinds.

**Base64.** Written in-tree (RFC 4648, strict — invalid characters,
misplaced padding and non-canonical trailing bits all rejected), with RFC
4648 vectors and a 0–256-length roundtrip property test.

## 5. Conformance evidence (design §5.6)

Unit tests (`cargo test -p nexa-http --features ws --lib` → **102 passed**,
of which **49 new**): FIPS 180-4 SHA-1 vectors (empty / `abc` / 56-byte
two-block edge / million-`a`); base64 vectors + property test; RFC 6455
§1.3 accept-key vector; handshake 400 matrix (each malformed field), 403
matrix (non-upgrade; fail-closed Origin; configured Origin exact-match),
403→101 transitions, require_protocol `400`, static-intersect selection
(+ unknown-token filtering, empty-static-list never echoes), extensions
ignored; close-code table; 21 frame-codec/session tests: echo ping→pong,
fragmentation reassembly, interleaved control during fragmentation,
unmasked ⇒ `1002`, RSV ⇒ `1002`, unknown opcode ⇒ `1002`, 126-byte
control ⇒ `1002`, fragmented control ⇒ `1002`, oversize frame ⇒ `1009`
(declared length), oversize reassembled message ⇒ `1009`, invalid UTF-8 ⇒
`1007`, reserved peer codes ⇒ `1002` (1006, 1015, 2000), application
range echoed, 1-byte close payload ⇒ `1002`, close echo with code and
reason, empty close ⇒ `1000`.

End-to-end over real TCP (`tests/websocket.rs`, `#![cfg(feature = "ws")]`)
→ **9 passed**:

| e2e test | Proves |
|---|---|
| `handshake_101_with_rfc_accept_then_echo_roundtrip_and_close` | 101 + RFC §1.3 worked accept key; echo text/binary; fragmentation echo; ping→pong; close echo 1000; TCP closes |
| `plain_http_get_to_ws_route_is_403` | 403 `websocket_upgrade_required`; `/plain` HTTP route unaffected |
| `malformed_handshake_is_400` | 400 bad key; 400 wrong version; `Connection: close` on the response |
| `origin_is_fail_closed` | 403 default; 403 mismatch; 101 exact match |
| `subprotocol_negotiation_is_static_intersect_only` | server-order select; no-match ⇒ 101 without header; `require_protocol` ⇒ 400; match ⇒ 101 echo |
| `unmasked_client_frame_is_closed_with_1002` | wire behavior |
| `oversized_declared_frame_is_closed_with_1009` | declared 300,000-byte frame rejected without waiting for the payload |
| `invalid_utf8_text_is_closed_with_1007` | wire behavior |
| `graceful_shutdown_sends_close_1001` | `RunningServer::shutdown()` on an idle WS session ⇒ peer receives close `1001`; drain is clean |

Protocol-violation close frames also carry a short static reason string
(e.g. `client frame not masked`); the e2e asserts the code bytes, not the
reason.

**Feature OFF (default):** full workspace run, 1.100.1 —
**EXIT=0, 171 targets / 1360 passed / 0 failed** (baseline was 170/1360;
the only new target is the cfg-gated `websocket` integration binary,
empty without the feature). Behavior unchanged (PD-11).
**Feature ON:** `cargo test -p nexa-http --features ws` → lib 102,
server 16, reliability 7, client 0/empty, websocket 9 — **134 test
functions passing, 0 failing**. `--features tls,ws` composition compiles.
`cargo tree --no-default-features --features ws --edges normal` shows
**no `nexa-tls` and no OpenSSL** in the closure; the WS test binaries'
`ldd` output contains only `linux-vdso`, `libgcc_s`, `libc`, `ld-linux`
— **no `libssl`/`libcrypto`** (the unused dev-dependency is not linked).
The WS accept-key path provably never touches OpenSSL; SHA-1 runs in-tree.

## 6. Unsafe inventory delta (before → after)

| | sites | crates |
|---|---|---|
| Before (`678740c`) | **97** | **37** |
| After (`da35526` + this report) | **97** | **37** |

**Delta: zero new sites.** `unsafe_inventory.py --check` re-run after the
implementation: **97 sites / 37 crates, all classified and dispositioned**.
Kinds unchanged (`unsafe_block` 79, `unsafe_impl` 4, `extern_c` 12,
`fn_ptr_type` 1, `unsafe_fn` 1); zero `unbounded`; `nexa-http` remains
`#![forbid(unsafe_code)]`. PD-22 respected as amended-by-PD-25 (PD-25
exists precisely so the WS slice fits the cap). PD-18's ≤ 99/37 untouched.

## 7. Tests before → after

| Suite | Before (baseline) | After |
|---|---|---|
| workspace default (1.100.1) | 170 targets / 1360 / 0 | **171 targets / 1360 / 0** (+1 empty cfg-gated target) |
| nexa-http lib (default) | 53 / 0 | 53 / 0 (unchanged) |
| nexa-http lib (`--features ws`) | n/a | **102 / 0** (+49) |
| nexa-http `tests/websocket.rs` (`--features ws`) | absent | **9 / 0** |
| workspace `--features ws` (nexa-http) | n/a | 102 + 7 + 16 + 9 = **134 / 0** |
| `--features tls,ws` composition | n/a | compiles (`cargo check --all-targets`) |
| nexa-http `--features tls` (e2e, impl-2) | 13 e2e green | untouched (not re-run this session beyond `cargo check`; PD-24 preserved — no TLS code modified) |
| unsafe inventory | 97/37 green | 97/37 green |
| MSRV 1.97.0 | CI authoritative | CI authoritative (unchanged posture; fmt/clippy likewise — see §9) |

## 8. Gates narrowed / removed / retained

- **Behavioral gates: none narrowed or removed.** No test was weakened,
  skipped, or deleted; the only cfg-gating added is additive
  (`#[cfg(feature = "ws")]`), inert by default.
- Inventory gate: retained, green at 97/37.
- CI workflows: unchanged (PD-21). fmt/clippy: not locally provisionable
  on 1.100.1 in this sandbox (no `rustfmt`/`clippy` in the pip-provided
  toolchain) — **CI remains the authority** for fmt/clippy/MSRV, exactly
  as for impl-2/impl-4; nothing is claimed locally that wasn't run.
- PD-11 default behavior: preserved (default build byte-identical modulo
  one empty test target; `patterns()` output unchanged when the feature is
  off — verified by the unchanged default suite).
- SECURITY_REVIEW.md: untouched (impl-5 gate). X-29/A-12G-07: OPEN.
  v0.1.0-rc.1 (`9d9814b`): untouched. Recovery branch: untouched.
- No OPEN OQ resolved. No release/marketing claim made anywhere.

## 9. Local verification log (commands and results)

1. `cargo test --workspace` (1.100.1, bfd RUSTFLAGS+RUSTDOCFLAGS):
   EXIT=0; 171 targets; 1360 passed / 0 failed. (`/tmp/13b3c-after2.log`;
   baseline `/tmp/13b3c-baseline.log`.)
2. `cargo test -p nexa-http --features ws`: lib 102, reliability 7,
   server 16, websocket 9 → **134 / 0**.
3. `cargo check -p nexa-http --all-targets --features tls,ws`: clean.
4. `cargo tree -p nexa-http --no-default-features --features ws
   --edges normal`: no `nexa-tls`, no OpenSSL. `ldd` on both WS test
   binaries: no `libssl`/`libcrypto`.
5. `python3 tools/security/unsafe_inventory.py --check`: **97 / 37 OK**.
6. FIPS/RFC vectors (SHA-1, base64, RFC 6455 §1.3 accept) run as unit
   tests in (2).
7. SHA-1-only scope check: `runtime/nexa-tls/src/sys.rs` still declares
   no SHA-1/EVP symbols; no new `extern` blocks anywhere; no new crates;
   `Cargo.lock` diff empty.

## 10. CI at this head

CI at `8bfcb57` (fmt close-out round 5; `da35526` plus six fmt/report
commits `3257b87`, `8fa6ca0`, `185253b`, `fc69630`, `3242f57`,
`8bfcb57`): **green** on both the push and the pull_request runs for
that head.

- `Nexa CI` — push `52439895398`, pull_request `52439900436` (3m13s /
  3m18s): `OQ-1 Rust Toolchain Provisioning Gate (1.100.1)` **success**
  (fmt scoped gate, clippy, build/test); `MSRV floor (1.97.0)`
  **success** — fmt, clippy `-D warnings`, unit+integration tests on
  1.97.0 (no local 1.97.0 wheel; the MSRV job is the evidence);
  `Docs, Links & Phase 1-2 Spikes` **success**; `Interop example
  (C, Python, Node)` **success**; `OQ-3 Android NDK r30 Experiment 9A`
  skipped (manual / opt-in).
- `Nexa Release Gates` — push `52439895417`, pull_request
  `52439900347`: **success** (build reproducibility, supply chain,
  sanitizers, SBOM).
- `Android 9G Integration` — pull_request `52439900378`: **success**.

Six fmt rounds were needed after the implementation head (`8fa6ca0`,
`185253b`, `fc69630`, `3242f57`, `8bfcb57`); CI fmt annotations were
applied verbatim each round. Round 4 collapsed onto one line what
round 3 had expanded by hand; round 5 split the argument chain
vertically after the round-4 one-liner (92 col) still tripped
`chain_width`. Net lesson for the close-out log: the CI tail-window
annotation is authoritative and shifts down the file as earlier hunks
land — intermediate absence from the window proves nothing.

PD-21: no feature flag is enabled in any workflow, so CI's
default-feature signal remains the operative gate; the `ws` suite is
**local evidence only until impl-5** — the 134 `--features ws` tests
recorded in §9 are not exercised by CI.

## 11. Commit record

1. `678740c` — impl-3 report head after blocked phase (baseline).
2. `7459adb` — PD-25 recorded. Pushed.
3. `1699bd4` — ADR-0053 decision 7 amended per PD-25. Pushed.
4. `da35526` — WS implementation + tests (code/tests; **no report
   section** — this file carries it). Pushed.
5. `3257b87` — this report (full rewrite; BLOCKED phase preserved at
   `2f54bca`). Pushed.
6. `8fa6ca0` — fmt close-out round 1 (overlong lines, ws module + WS
   e2e). Pushed.
7. `185253b` — fmt close-out round 2 (CI annotation hunks). Pushed.
8. `fc69630` — fmt close-out round 3 (vertical tuple-variant args,
   u32 array literal, closure-block collapse, blank-line removal,
   `patterns.extend` first attempt). Pushed.
9. `3242f57` — fmt close-out round 4 (one-line collapses: `server.rs`
   middleware.run, `patterns.extend` one-liner, `B64_ALPHABET`, block
   arm for the Sec-WebSocket-Key error, two-line `is_some_and` chain).
   Pushed.
10. `8bfcb57` — fmt close-out round 5 (`patterns.extend` argument
    chain split vertically per `chain_width`). Pushed. **CI green at
    this head (§10).**
11. This follow-up commit — records green CI (§10). Pushed.

## 12. Handoff to 13B-impl-4 — and the open owner items

- **Do not start 13B-impl-4/5** in this commission's scope. WS is done
  at this gate; impl-4 (HTTP reactor transport per the commission
  numbering) remains unstarted.
- **Owner item 1 — design erratum (§0).** Ratify the one-line GUID
  correction in `PHASE_13_13B_DESIGN.md` §5.2 (recommended), or instruct
  this session to land the corrected constant differently. The code is
  already RFC-correct; only the doc is stale.
- **Owner item 2 — PD-25 scope guard.** Any future in-tree cryptography
  beyond the WS accept key (SHA-256, HMAC, …) requires a separate ADR
  and owner sign-off. Not requested, not queued.
- **Impl-5 (not started):** enable `ws` (and `tls`) in CI with parity/
  stress coverage + the workflow proposal for owner sign-off; SECURITY_
  REVIEW.md gate; feature-on matrix.

## Appendix A — the blocked phase (condensed)

> Historical record; the full blocked text (status block, §5 "no
> implementation", §7 enumeration tables, PD-21…PD-24 normalization
> notes) is preserved verbatim in git at `2f54bca`
> (`reports/PHASE_13_13B_IMPL_3_REPORT.md`). The status, inventory
> story and handoff above supersede it.

# Phase 13B-impl-3 Report — WebSocket (RFC 6455 minimal) — **BLOCKED**

- **Date:** 2026-12-28
- **Branch:** `arena/7debe82d-nexa` (HEAD at session start: `32d8ce8`)
- **PR:** #49 (open; merge = owner; never merged here)
- **Status: BLOCKED — implementation not started.** Owner decision
  PD-22 (impl-3 unsafe cap: **zero new sites expected**) conflicts with
  the normative vehicle for the `Sec-WebSocket-Accept` key
  (ADR-0053 decision 7 / design §5.2: system OpenSSL `EVP`/`SHA1` via
  the `nexa-tls::sys` boundary). The existing boundary has **no
  SHA-1/EVP symbols**, so the ADR-conformant implementation *requires*
  new bounded extern sites (+ one calling `unsafe` block). Per PD-22's
  own rule: **STOP → BLOCKED with exact enumeration + owner question.**
  No WS code is committed; the `ws` feature remains non-existent;
  default behavior is byte-identical to 32d8ce8.

## A.1 What the blocked phase contained

Drift recovery #5; 1.100.1 provisioning; baseline re-measure
(170/1360 exact match); PD-21…PD-24 recorded (`eb60358`); ADR-0053 WS
acceptance scoped to impl-3 (`b6d2d55`); this blocked report (`2f54bca`,
CI green). Blocker enumeration: the ADR vehicle would require ≥ 2 new
`extern_c` (`EVP_sha1`, `EVP_Digest`) + 1 `unsafe_block` (97 → 100/37,
breaking PD-18's ≤ 99 ceiling) or shape (b) (`SHA1()` extern + 1 site ⇒
99/37); option (ii) in-tree safe-Rust SHA-1 was recommended and
authorized by the owner as **PD-25** (commit `7459adb`), with ADR-0053
decision 7 amended (`1699bd4`). Implementation then landed as `da35526`.
The full blocked text, including the enumeration tables and the open
question as originally posed, is preserved in git history at `2f54bca`.
