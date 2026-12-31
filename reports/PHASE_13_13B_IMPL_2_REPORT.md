# Phase 13B-impl-2 Report — TLS Termination (System OpenSSL) in `nexa-http`

- **Date:** 2026-12-28
- **Branch:** `arena/7debe82d-nexa` (HEAD at session start: `a7179f5`)
- **PR:** #49 (open; merge = owner; never merged here)
- **Commission:** 13B-impl-2 (brief 2026-12-28). Plan-normative:
  `docs/architecture/PHASE_13_PLAN.md` §5.13B (requirement 2: TLS
  termination in the HTTP server, system OpenSSL boundary as today, min
  TLS 1.2, no fallback). Design-normative:
  `docs/architecture/PHASE_13_13B_DESIGN.md` §4; companion
  `reports/PHASE_13_13B_DESIGN_REPORT.md`. ADR-0054 (new; TLS-specific
  amendment to ADR-0053), accepted **for 13B-impl-2 scope only** this
  session.
- **Sequencing note (recorded, not silent):** the design numbers this
  work "13B-impl-3" (§8 sub-milestone table) and calls the HTTP Reactor
  transport "13B-impl-2"; it also states those two are
  **order-independent** and both precede WebSocket. The commission
  brief assigns TLS termination as *this* session ("13B-impl-2"). The
  work is identical; only the numbering differs. The reactor-feature
  slice (`TransportKind` / `with_transport`) is **not** implemented and
  remains unauthorized.
- **Status:** implementation committed; **CI green at `67462fb`**;
  **13B-impl-3 (and all later steps) NOT started.**

---

## 0. Pre-conditions

### 0.1 Drift recovery (incident #4, 2026-12-28)

At session start, HEAD was found at **`15229c3`** (= `main` merge commit)
on `arena/7debe82d-nexa` with a dirty tree — the same external `.git`
rollback class as incidents #1–#3. Recovery (same playbook):

1. Backup: `/tmp/nexa-13b2-backup/drift4.patch` (348,768 B),
   `drift4.status` (130 entries). `/tmp` is volatile — not durable.
2. `git fetch origin arena/7debe82d-nexa` → `a7179f5` (as expected).
3. Content-equality verification: all **57 modified** tracked files
   byte-identical to `origin/arena/7debe82d-nexa` (verified via
   `git show` + byte compare); all **97 untracked** files likewise
   byte-identical (they are arena-branch files present as worktree
   leftovers). **Zero CONTENT-DIFFERS.**
4. `git reset --hard origin/arena/7debe82d-nexa` → clean `a7179f5`.
   No force-push; no history rewrite; `recovery/13c-animations-096042d-drifted`
   untouched.

### 0.2 Toolchain provisioning (1.100.1)

`/tmp` had been wiped since 13B-impl-1 (`/tmp/venv1100` gone). The
split-wheel PyPI distribution requires **three** wheels; the naive
`rustc-bin` install alone yields an `librustc_driver`-less broken
`rustc`. Recreated via `python3 -m venv /tmp/venv1100 &&
pip install rustc-bin==1.100.1` (pulls `rustc-bin-driver==1.100.1` and
`rustc-bin-llvm==1.100.1`); `rustc/cargo/rustdoc` 1.100.1 verified.
1.97.0 has no PyPI wheel (confirmed again; CI `msrv-floor-1-97` is the
owner-accepted MSRV evidence — PD-14).

### 0.3 Baseline verification (against the 13B-impl-1 report totals)

At clean `a7179f5` (before any change):

| Metric | Result |
|---|---|
| Rust 1.100.1 unit+integration (`--workspace --locked --offline -j 2`, bfd RUSTFLAGS) | 132 targets / **1290 passed / 0 failed** |
| Rust 1.100.1 doctests (same + `RUSTDOCFLAGS` bfd recipe) | 37 targets / **70 passed / 0 failed** |
| **Combined** | **169 targets / 1360 passed / 0 failed** — matches the 13B-impl-1 report §5 |
| CI at `a7179f5` (1.97.0 MSRV fmt/clippy/tests, OQ-1, docs, supply chain, …) | **fully green** (queried via `gh pr checks`; see impl-1 report §11) |

First baseline run recorded 1 failure (nexa-async doctest: "the
self-contained linker was requested…") — root-caused to the missing
`RUSTDOCFLAGS` bfd recipe (the 12B recipe applies it to doctests, not
also via RUSTFLAGS); doctest re-run green; counts reconcile exactly.
No source was changed; no unexplained delta.

Frozen parser/sema/HIR: **zero touches** (`git diff --stat` over
`compiler/nexa-parser`, `compiler/nexa-sema`, `compiler/nexa-hir`,
`compiler/nexa-mir` is empty for this session's commits).

## 1. Step commits

1. `ae86010` — `13B-impl-2: ADR-0054 (TLS termination, impl-2 scope only)
   + PD-20 (impl-2 cap: 0 new unsafe sites; 97/37 unchanged); ADR-0053
   scope note; docs-only`. Pushed (`a7179f5..ae86010`).
2. `9e046fc` — implementation (§3) + tests + inventory line refresh
   + this report.
3. `523f806`, `2baa13c` — fmt close-out rounds (CI-driven).
4. `67462fb` — clippy close-out (CI-driven).

## 2. Unsafe cap for impl-2 — proposal, enumeration, PD-20

The 13B-impl-1 cap was ≤ 99 sites / 37 crates (we sat at 97/37). The
commission required proposing a conservative impl-2 cap **before**
implementing.

**Exact enumeration of unsafe sites the OpenSSL wrapper needs: none
new.** The OpenSSL 3 boundary already exists, reviewed and inventoried,
at `runtime/nexa-tls/src/sys.rs` (2 `extern_c` sites: declaration of the
FFI; all needed symbols — `SSL_CTX_new`, `SSL_CTX_use_certificate_chain_file`,
`SSL_CTX_use_PrivateKey_file`, `SSL_CTX_check_private_key`,
`SSL_CTX_set_verify`, `SSL_CTX_load_verify_locations`,
`SSL_CTX_set_default_verify_paths`, `SSL_CTX_ctrl` (min-version),
`SSL_CTX_set_options`, `SSL_new`, `SSL_set_fd`, `SSL_accept`, `SSL_read`,
`SSL_write`, `SSL_shutdown`, `SSL_free`, `SSL_CTX_free`, `SSL_get_error`,
`ERR_get_error`, `ERR_error_string_n`, …) and
`runtime/nexa-tls/src/lib.rs` (42 `unsafe_block` + 1 `unsafe_fn` call
sites and 3 `unsafe_impl` assertions). The inventory of the call surface
impl-2 uses (`TlsAcceptor::new` → cert/key load + min-version +
verify config; `TlsAcceptor::accept` → `SSL_accept`; `TlsStream:
Read+Write+Transport`) maps **entirely** onto pre-existing, per-site
PD-3-dispositioned records in `tools/security/unsafe_baseline.json`
(5/5 reactor records untouched; nexa-tls records: `justified` for the
mechanical declarations and creator-call wrappers, `bounded` for the
pointer/lifetime-carrying call sites; all `accepted`; **zero
`unbounded`**).

**Proposed and recorded cap — PD-20 (docs-only, `ae86010`): 0 new
unsafe sites; inventory remains exactly 97 sites / 37 crates.**
`nexa-http` stays `#![forbid(unsafe_code)]`. Any discovery requiring
≥ 1 new site ⇒ STOP → BLOCKED with exact enumeration + owner question.
No blanket lift; PD-3, PD-2, PD-11, PD-14 all preserved. SECURITY_REVIEW.md
untouched (impl-5 gate). The alternative ("≤ N new sites" headroom) was
considered and rejected as audit theater — the wiring is safe Rust.

**ADR-0054** (new, 122 lines) records the decision as an amendment to
ADR-0053, **Accepted for 13B-impl-2 scope only**; ADR-0053's status line
gained a cross-reference; the decisions index (`docs/decisions/README.md`)
gained the ADR-0054 row; `PHASE_13_DECISIONS.md` gained PD-20 (PD-18's
99/37 ceiling explicitly **not widened**). Design-numbering note carried
into both records.

## 3. Implementation summary

Files changed (vs `ae86010`):

| File | Change |
|---|---|
| `runtime/nexa-http/Cargo.toml` | `[dev-dependencies] nexa-tls` (workspace path dep; enables the e2e tests; **no new external source, PD-7 untouched, `Cargo.lock` unchanged**) |
| `runtime/nexa-http/src/server.rs` | `ConnectionJob` enum (`Plain(box)` / TLS: raw `nexa_net::TcpStream`); `JobQueue` carries it; acceptor hands plain sockets boxed and TLS sockets raw; **TLS handshake runs on the worker** (blocking, under the same socket deadlines as any connection, never on the acceptor, never on a reactor); `tls_handshake()` failure ⇒ structured `tls_handshake_failed` warning + `tls_handshake_errors` counter + connection dropped (**never plaintext fallback**); `ServerBuilder::with_tls(TlsServerConfig)` (cfg `tls`), acceptor built at `build()` — missing OpenSSL / cert / key / CA aborts the build (**fail-closed**); `ServerStats::tls_handshake_errors` added (additive, `render()` extended); `Shared::tls` holds the pre-built acceptor |
| `runtime/nexa-http/src/lib.rs` | `#[cfg(feature = "tls")] pub use server::TlsServerConfig;` + `pub use nexa_tls::TlsVersion;`; security-posture doc line updated |
| `runtime/nexa-http/tests/tls_termination.rs` (new) | 13 tests (§5) |
| `runtime/nexa-tls/src/sys.rs` | new constant `SSL_VERIFY_FAIL_IF_NO_PEER_CERT = 0x02` (not unsafe; +4 lines) |
| `runtime/nexa-tls/src/lib.rs` | **behavioral fix:** server-side `require_client_cert` now sets `SSL_VERIFY_PEER \| SSL_VERIFY_FAIL_IF_NO_PEER_CERT`. Previously (`SSL_VERIFY_PEER` alone) a client presenting **no** certificate completed the handshake — i.e. "require" was not enforced. Found by this session's e2e test (fail-before evidence). No signature/API change; client-side verify unchanged |
| `tools/security/unsafe_baseline.json`, `docs/release/UNSAFE_INVENTORY.md` | tool-generated line-number refresh (sys.rs/lib.rs shifts); **zero new records, zero reclassifications; `--check` green at 97/37** |
| `runtime/nexa-http/Cargo.lock` | unchanged (nexa-tls was already recorded as nexa-http's optional dep) |

Behavioral notes:

- **Public API is additive and feature-gated.** Without `--features tls`,
  the crate is byte-for-byte the old behavior (acceptor boxes
  `Plain` jobs; counters gain an internal field that always reads 0 on
  non-TLS builds; `stats()` output gains one `tls_handshake_errors`
  field — additive, defaulted).
- **No ALPN, no resumption, no tickets, no keylog, no multi-cert SNI,**
  no cert hot-reload; reload = restart. Static single cert; client SNI
  accepted and otherwise ignored. HTTP/1.1 only.
- **min_version floor is TLS 1.2** and unlowerable (the `TlsVersion`
  enum has no weaker variant); `Tls13` selectable.
- **mTLS (`client_auth`):** CA bundle required and verified; cert-less
  clients are now rejected (see sys.rs/lib.rs fix). Enforcement is
  server-side; TLS 1.3 may deliver the `certificate_required` alert to
  the client *after* its flight — clients observe the failure at
  `connect()` or at the first read; either is fail-closed (no HTTP
  response is ever emitted). Positive mTLS (client presents a cert) is
  not constructible with the current nexa-tls client API (no client-cert
  support); documented, not silently skipped — the enforcement path is
  covered by the reject test.
- **Plaintext path unchanged**; `Connection: close` honoured; keep-alive
  unchanged; health routes served over TLS like any other route.

## 4. Unsafe inventory delta (before → after)

| | sites | crates | unsafe_block | unsafe_fn | unsafe_impl | extern_c |
|---|---|---|---|---|---|---|
| Before (`a7179f5`) | **97** | **37** | 79 | 1 | 4 | 12 |
| After (this head) | **97** | **37** | 79 | 1 | 4 | 12 |

**Delta: 0 new sites (PD-20).** Line numbers of pre-existing nexa-tls
records shifted (sys.rs +4 const lines; lib.rs mTLS edit) — refreshed by
`unsafe_inventory.py --emit --update` + manual restoration of the
tool-dropped dispositions/notes (positional, verified 1:1 against the
pre-update backup), then `--doc` and `--check` (**green, 97/37**). The
unsafe cap accounting from impl-1 (§12 there) stands unchanged:

| Bucket | After | PD-20 / PD-18 |
|---|---|---|
| Total sites | **97** | ≤ 99 ceiling untouched; **2 sites headroom remains** for 13B-impl-3…5 |
| New in impl-2 | **0** | 0 allowed (PD-20) |
| `unbounded` | **0** | 0 |
| nexa-http `unsafe` | **0** (`forbid`) | 0 |

## 5. Tests (before → after)

**Fail-before.** The `tls` feature pre-existed with **no code behind it**
(`with_tls`/`TlsServerConfig` did not exist; the e2e test file does not
compile against the old API). In-session dynamic fail→pass: before the
`FAIL_IF_NO_PEER_CERT` fix, `mtls_server_rejects_clients_without_a_certificate`
**failed** (handshake completed); after the fix: passes (12/13 → 13/13).

**New e2e + unit evidence** (`cargo test -p nexa-http --features tls`):

- unit 53/53 (unchanged), `tests/server.rs` 7/7 (unchanged),
  `tests/reliability.rs` 16/16 (unchanged),
  **`tests/tls_termination.rs` 13/13 (new):**
  loopback TLS e2e vs test CA (GET /ok, GET /json) •
  wrong-CA client rejected + server keeps serving •
  SAN/hostname mismatch rejected •
  mTLS: cert-less client gets no HTTP response •
  plaintext client gets no HTTP response on the TLS port •
  failed handshakes counted (`tls_handshake_errors`) •
  fail-closed startup ×3 (missing cert; key mismatch; unreadable client CA) •
  min-version floor TLS 1.2 • system-trust client config builds without egress •
  `is_available()` gate.
- Test certs are throwaway, generated on the fly with `openssl req
  -x509` (RSA-2048, 1-day, SAN `localhost,IP:127.0.0.1`); none committed.

**Missing-OpenSSL fail-closed, runtime-verified.** `build.rs` treats
`NEXA_TLS_LIB_DIR` as *additional* (never a hiding mechanism), so a true
missing-libs runtime was simulated by temporarily patching the search
list (uncommitted; reverted after): the stub compiled, and a scratch
binary (also uncommitted; deleted after) proved `ServerBuilder::build`
aborts with `[config] TLS termination: TLS unavailable: no OpenSSL 3
shared libraries on this host`. The plain-Rust fail-closed chain
(`TlsAcceptor::new` error → `build()` error) is identical for any
`TlsError` and is test-verified for the cert/key/CA cases.

**Full workspace at the implementation head** (doctests; bfd recipe;
`--locked --offline -j 2`; `CARGO_TARGET_DIR=/tmp/target-1100-13b2`):

| Metric | Result |
|---|---|
| `test result:` lines | **170** (169 baseline + 1 new empty `tls_termination` target under default features) |
| passed | **1360** (baseline 1360; +0: the new target runs 0 tests without `--features tls`; the 13 TLS tests run under the feature configuration, recorded above) |
| failed | **0** |
| `CARGO_EXIT` | **0** (log `/tmp/13b2-fullsuite.log`) |
| nexa-tls in isolation | **3/3 unit + 7/7 integration** (unchanged) |
| `cargo test -p nexa-http --features tls` | **89/89** (53 + 7 + 16 + 13) |

**CI**: observed **green** at the final head `67462fb` (both the 1.100.1
OQ-1 gate and the 1.97.0 MSRV floor pass, including fmt and
`clippy -D warnings`; MSRV 1.97.0 evidence comes from that job — no local
1.97.0 wheel). Note CI does **not** enable `nexa-http/tls` (workspace
feature flags unchanged); the 13 TLS e2e tests were run locally with
OpenSSL 3.0.20 and are recorded here — enabling them in CI is an explicit
owner call (workflow change), deliberately not taken.

## 6. Gates narrowed / removed / retained

- **Behavioral gates:** none narrowed or removed. Plaintext path
  byte-identical; `reliability.rs` 16/16 unchanged; no existing test
  weakened or deleted.
- **Inventory gate:** unchanged — `--check` green at **97/37**.
- **Frozen stages (PD-11):** parser/sema/HIR/MIR zero touches.
- **PD-2:** preserved (documented C-layer exception, in nexa-tls only).
- **PD-7:** no new external sources; workspace `Cargo.lock` unchanged.
- **PD-19:** reactor opt-in untouched; thread-per-connection default
  untouched; `TransportKind` not started.
- **SECURITY_REVIEW.md:** untouched (impl-5 gate); the HTTP/TLS
  boundary-table row update is queued for that gate.
- **No release claims**; `v0.1.0-rc.1` (`9d9814b`) untouched.

## 7. Preserved state / non-claims

- OQ-RND-05, OQ-ANI-03 RESOLVED (unchanged). X-29/A-12G-07 OPEN.
  13C-pending-future OPEN. PD-2/PD-11/PD-14/E0910/B-1 unchanged.
- PD-15…PD-19 unchanged; PD-18 ceiling not widened; **PD-20** added
  (0-new-sites cap for this slice). ADR-0053 remains Accepted for
  impl-1 scope only; ADR-0054 accepted for impl-2 scope only; impl-3…5
  unauthorized.
- `recovery/13c-animations-096042d-drifted` untouched.
- **No claims** that the reactor path supports TLS (it does not exist);
  no throughput claim; no macOS/kqueue claim (design-only, unverified);
  no hermetic-TLS claim (system OpenSSL varies per host); no C-certificate
  hot-reload; no ALPN; no HTTP/2.
- nexa-tls now *enforces* `require_client_cert` (behavioral change
  within the audited boundary; no API change; inventory counts unchanged).

## 8. Handoff to 13B-impl-3 and beyond (NOT started)

Design order note: the design's remaining slices — HTTP reactor feature
(its "13B-impl-2": `TransportKind`, `ServerBuilder::with_transport`,
fallback parity + soak) and WebSocket (its "13B-impl-4": RFC 6455
handshake/codec/close, ≤ 2 bounded SHA-1 sites budget per PD-18
headroom), then closure ("13B-impl-5": ADR-0053 sign-off,
SECURITY_REVIEW.md row update, baselines, CI). Per the brief these are
**not started** and require their own commissions. Also owed by this
slice's CI question: enabling `nexa-http --features tls` in CI is an
owner call (workflow change) not taken here; until then the TLS e2e
gates run only in commissioned sessions (e.g. this one).

## 9. Commit record

1. `a7179f5` — impl-1 HEAD (baseline).
2. `ae86010` — docs-only: ADR-0054 + PD-20 + ADR-0053 scope note +
   decisions index. Pushed.
3. `9e046fc` — implementation + tests + inventory line refresh + this
   report. Pushed.
4. `523f806` — fmt close-out (vertical chain for the
   `tls_handshake_errors` fetch_add; unwrap the 124-char format! literal
   via `concat!`; deterministic export order). Pushed.
5. `2baa13c` — fmt round 2 (2024-style import order per rustfmt:
   cfg items inline with singles before groups; single-line debug arm;
   map_err chain; wrapped reason array). Pushed.
6. `67462fb` — clippy close-out (`infallible_destructuring_match` in the
   non-TLS worker arm). Pushed. **CI green at this head.**

## 10. Verification performed this session

- Drift #4 recovery: backup → content-equality proof (57 modified +
  97 untracked, all byte-identical to origin) → hard reset; recorded.
- Baseline at `a7179f5` re-measured and reconciled (§0.3); the one
  initial doctest failure traced to the missing RUSTDOCFLAGS recipe,
  not to source.
- Full workspace suite at the implementation head: **170 targets /
  1360 passed / 0 failed / CARGO_EXIT=0**; `cargo test -p nexa-http
  --features tls`: **89/89**; nexa-tls isolated: 10/10.
- `unsafe_inventory.py --check`: **green, 97/37** (PD-20 respected;
  zero new sites, zero reclassifications).
- Fail-closed: missing-OpenSSL path runtime-verified (forced-stub
  scratch, then reverted — `git status` clean of the patch);
  cert/key/CA fail-closed paths test-verified ×3; mTLS enforcement
  runtime-verified (alert `certificate_required` server-side; client
  observes failure at connect or first read; no HTTP response).
- Lockfile: unchanged. PD-7: intact. Frozen stages: empty diff.
- CI at the implementation head `67462fb`: **green** — both
  `OQ-1 Rust Toolchain Provisioning Gate (1.100.1)` and
  `MSRV floor (1.97.0)` pass (fmt scoped gate, `clippy -D warnings`,
  unit+integration tests; 1.97.0 evidence comes from the MSRV job —
  no local 1.97.0 wheel), and every other job passes (supply chain,
  sanitizers, reproducibility, SBOM, interop, Android/UI).
  Two fmt/clippy rounds were needed and are recorded as commits 4–6
  above (`523f806`, `2baa13c`, `67462fb`); the 13 TLS e2e tests are
  **not** exercised by CI (workflows do not enable
  `nexa-http --features tls`) — they were run locally with OpenSSL
  3.0.20 and are recorded here; enabling the feature in CI remains an
  owner call, deliberately not taken.
