# Phase 13 Owner Decisions (PD-15 … PD-47)

> Recorded 2026-12-28 at the start of the **13B-impl-1** commission
> (`arena/7debe82d-nexa`, HEAD `a6f2767` at record time). These are
> **post-plan** decisions (plan §5.13B does not number them). Phase 12's
> PD-1…PD-14 remain canonical in `docs/release/PHASE_12_DECISIONS.md` and
> are unchanged. Companion design: `docs/architecture/PHASE_13_13B_DESIGN.md`;
> ADR: `docs/decisions/ADR-0053-async-reactor-tls-websocket.md` (Proposed →
> Accepted for 13B-impl-1 scope only, per that session's commission).
>
> Authority: release owner, 13B-impl-1 session brief, 2026-12-28 (PD-15…PD-19); 13B-impl-2 session brief, 2026-12-28 (PD-20); 13B-impl-3 session brief, 2026-12-28 (PD-21…PD-24); 13B-impl-3 (continuation) session brief, 2026-12-28 (PD-25); 13B-impl-4 session brief, 2026-12-29 (PD-26); 13B-impl-5 session brief, 2026-12-30 (PD-27…PD-28); 13D-impl-1 session brief, 2026-12-29 (PD-36…PD-39); 13D-impl-3 session brief, 2026-12-30 (PD-44); 13F-impl-1 session brief, 2026-12-31 (PD-45…PD-47).

PD-15 … PD-19 answer the five open questions recorded in ADR-0053
("Open questions"). They are binding for 13B-impl-1…13B-impl-5.

---

## PD-15 — No vendored `libc`: raw `extern "C"` only (13B)

**Decision (owner-approved, 2026-12-28).** The reactor's FFI boundary is
**hand-written raw `extern "C"`** declarations (`epoll_create1`,
`epoll_ctl`, `epoll_wait`, `eventfd`, `fcntl`, `epoll_event` /
`epoll_data` as `#[repr(C)]` structs). The `libc` crate is **not**
adopted in Phase 13B.

**Rationale.** A vendored `libc` would introduce thousands of
`unsafe-adjacent` sites at its own FFI boundary, which is outside the
≤ 12-site carve-out cap (PD-18) in any meaningful audit. Raw `extern "C"`
fits the cap and keeps every declaration individually reviewable. kqueue
stays design-only / unverified (no macOS host — PD-9 blocks verification;
see PD-17), so macOS externs are not written in 13B.

**Revisit criteria.** A future phase that needs more than ~12 reviewed
FFI sites, or a supported macOS target with a budgeted runner, may
re-open this decision with a new ADR and PD-7 vendoring decision.

## PD-16 — TLS stack stays on system OpenSSL (13B)

**Decision (owner-approved, 2026-12-28).** The HTTP server terminates
TLS on the **system OpenSSL 3** boundary exactly as `nexa-tls` does today.
Vendored pure-Rust TLS (`rustls` + `ring`) is **rejected for 13B**:
`ring` carries its own `unsafe` sites and would break the ≤ 12-site cap
(PD-18), and vendoring adds two crates under PD-7.

**Rationale.** Plan-normative (PHASE_13_PLAN.md §5.13B: "system OpenSSL
boundary as today"); preserves the verified 12D/12E boundary-table row
("system OpenSSL 3; no vendored crypto; no in-tree TLS") instead of
introducing a new, larger trust surface inside a sprint.

**Limitation (documented, not a defect).** OpenSSL version varies per
host; 13B makes no hermetic-TLS claim. If hermetic TLS becomes a
requirement later, it requires a separate ADR and a separate unsafe
carve-out sized for the vendored stack.

**Revisit criteria.** Any hermetic-TLS proposal; any host without
OpenSSL 3 (the `TlsError::Unavailable` fail-closed path documents the
current behavior); a security advisory affecting the system-OpenSSL
linking model.

## PD-17 — kqueue is design-only in 13B; closure is Linux-only

**Decision (owner-approved, 2026-12-28).** Phase 13B closes **Linux
only**. The macOS kqueue backend remains **design-only and unverified**
(recorded discrepancy in ADR-0053). PD-9 (device/platform provisioning
policy) blocks macOS verification in the current sandbox; no macOS
runner is budgeted for 13B.

**Rationale.** Verifying an untested backend would violate the
evidence-first standard; shipping it "as if verified" would be worse.
The reactor API is designed so kqueue can be added additively (same
trait/backends shape, `cfg(target_os = "macos")` TU) without a breaking
change.

**Revisit criteria.** A macOS runner becomes available to CI (or a
budgeted verification machine); revisit then for a 13B-kqueue or later
sub-milestone. Until then: **kqueue is unverified; no macOS claim is
made anywhere.**

## PD-18 — Unsafe carve-out cap: ≤ 12 sites / +1 crate (APPROVED)

**Decision (owner-approved, 2026-12-28).** The 13B unsafe carve-out is
capped at **≤ 12 new unsafe sites in exactly one new audited crate**
(`runtime/nexa-reactor`). The inventory moves from **87 sites / 36
crates to at most 99 sites / 37 crates**. Requirements attached to this
approval, all binding:

1. Each site carries a **PD-3 disposition** (`bounded`/`justified`,
   `accepted` disposition, reviewer note in `unsafe_baseline.json`) in
   the 13B-impl reports. **Zero `unbounded`.**
2. **No blanket lift** of the 3-crate unsafe policy
   (`nexa-tls`, `nexa-db`, `nexa-platform/src/signals.rs`). The
   carve-out extends the allowlist by exactly one crate.
3. If implementation needs more than 12 sites: **STOP → BLOCKED** with
   the exact enumeration and an owner question. The cap is not raised
   silently, ever.
4. `unsafe_inventory.py --check` must stay green at every 13B commit;
   `docs/release/UNSAFE_INVENTORY.md` is regenerated (never hand-edited).
5. **PD-14 triggers preserved** (F-12D-04 stays Medium). **PD-2
   preserved:** the carve-out is a documented C-layer exception, not a
   claim that the core language becomes safe-by-annotation.
   **PD-11 preserved:** no frozen-stage change.

**Revisit criteria.** Any new unsafe site beyond the cap, any second
new unsafe crate, or any `unbounded` classification ⇒ immediate PD-18
review by the owner.

## PD-19 — Reactor stays opt-in for 13B closure; thread-per-connection remains default

**Decision (owner-approved, 2026-12-28).** For 13B closure the reactor
is **opt-in only**. Thread-per-connection remains the default transport.
Adding the reactor causes **zero behavioral change for existing users**.
Flipping the default (if ever) requires a **later owner ADR** backed by
the parity evidence (bounded-thread soak + benchmarks, 13H method),
recorded as a separate decision — it is explicitly **not** granted by
this PD or by ADR-0053's acceptance for 13B-impl-1.

**Rationale.** ADR-0018's blocking model is the verified default; an
unproven reactor has no business becoming the silent default. Parity
evidence must exist first.

**Revisit criteria.** 13B-impl-2/5 parity evidence published; owner
commissions a "default transport" decision with benchmark artifacts.

---

## Non-effects of this record

- No OPEN OQ is resolved by PD-15…PD-19.
- No existing PD is amended (PD-2/PD-11/PD-14 wording preserved verbatim).
- The RC tag `v0.1.0-rc.1` (`9d9814b`) is untouched.
- `SECURITY_REVIEW.md` boundary-table update remains a 13B-impl-5
  (impl-time) gate; this record does not edit it.
- Frozen parser/sema/HIR: zero touches.

## PD-20 — 13B-impl-2 (TLS termination) unsafe cap: **0 new sites** (APPROVED)

**Decision (owner-approved, 2026-12-28).** The 13B-impl-2 commission
(TLS termination in `runtime/nexa-http`, system OpenSSL) is approved to
proceed with **zero new unsafe sites**. The inventory must remain at
**97 sites / 37 crates** (the 13B-impl-1 post-carve-out level; PD-18's
ceiling of ≤ 12 sites / 37 crates — i.e. ≤ 99/37 — is **not** widened).
Requirements, all binding:

1. `nexa-http` stays `#![forbid(unsafe_code)]`. No new `unsafe` block,
   `unsafe fn`, `unsafe impl`, or `extern "C"` declaration is permitted
   anywhere in this slice. The entire FFI surface used is nexa-tls's
   pre-existing boundary (48 sites: 42 `unsafe_block` + 2 `extern_c` +
   1 `unsafe_fn` + 3 `unsafe_impl`; all `justified`/`bounded`, all
   `accepted`, zero `unbounded`, per `tools/security/unsafe_baseline.json`).
2. The `TlsServerConfig` type and the `with_tls` wiring are safe Rust
   only: certificate loading happens inside `TlsAcceptor::new` at
   `ServerBuilder::build` (fail-closed), and the handshake runs on a
   blocking worker.
3. `unsafe_inventory.py --check` must stay green at **exactly** 97/37
   with zero reclassification. If implementation discovers a genuine
   need for even one new unsafe site: **STOP → BLOCKED** with the exact
   enumeration and an owner question — the cap is never widened silently.
4. Zero `unbounded`; no blanket lift; PD-3 disposition per pre-existing
   site unchanged; PD-2/PD-11/PD-14 preserved (no frozen-stage touch,
   no new PD-14 trigger).
5. `SECURITY_REVIEW.md` remains untouched in this step; the boundary
   table row update is the 13B-impl-5 closure gate (design §4.2).

**Rationale.** The design already selected system OpenSSL with nexa-tls as
the *only* TLS stack; the bindings exist, are inventoried, and are
covered by ADR-0006/PD-16. Wiring them into the HTTP server is safe
Rust. Asking for new carve-out capacity would be audit theater; the
conservative cap is the truthful one.

**Revisit criteria.** Any new unsafe site in this slice ⇒ PD-20 review;
any proposal to vendor a TLS stack ⇒ PD-16/PD-7, not this PD.

## Non-effects of this record (PD-20)

- No OPEN OQ is resolved. No existing PD is amended (PD-2/PD-11/PD-14/PD-18
  wording preserved verbatim). `v0.1.0-rc.1` (`9d9814b`) untouched.
- 13B-impl-3 (HTTP reactor transport), 13B-impl-4 (WebSocket), and
  13B-impl-5 (closure) remain unauthorized by this record.
- The design's "13B-impl-3" (TLS termination) is commissioned as this
  session's "13B-impl-2" — order-independent per design §8; recorded,
  not silently renumbered in the design document.

---

## PD-21 — CI feature-enablement deferred to 13B-impl-5 (APPROVED)

**Decision (owner-approved, 2026-12-28).** TLS and WebSocket feature
flags are **not** enabled in CI in 13B-impl-3 (or 13B-impl-4). Both
feature-enabled CI runs (with parity/stress coverage) land in
**13B-impl-5** (the parity/verification slice), because that is the
session where thread-per-connection vs reactor can be compared with the
same features enabled. 13B-impl-5 will propose the exact CI workflow
change (likely a new feature-enabled job or an existing job's opt-in
flags) for owner sign-off at that session's start. Record and hold:

- Local TLS verification stays as 13B-impl-2 established (feature-enabled
  local runs with system OpenSSL; CI does not enable `nexa-http/tls`).
- Local WebSocket verification is in 13B-impl-3's scope the same way.
- No workflow file gains feature flags in 13B-impl-3/4; an edit that does
  so in those sessions is out of commission.

**Revisit criteria.** 13B-impl-5's start-of-session proposal, owner
sign-off required before any workflow changes land.

## PD-22 — 13B-impl-3 (WebSocket) unsafe cap: **0 new sites expected** (APPROVED)

**Decision (owner-approved, 2026-12-28).** The 13B-impl-3 commission
(WebSocket, RFC 6455 minimal, opt-in) proceeds with **zero new unsafe
sites expected**. The inventory must remain at **97 sites / 37 crates**
unless the owner explicitly decides otherwise (see the open question
below). Requirements, all binding:

1. `nexa-http` stays `#![forbid(unsafe_code)]`. WS framing (RFC 6455
   parsing, masking, fragmentation, ping/pong, close frames, subprotocol
   negotiation) is implemented as **pure Rust** over the existing
   socket/TLS abstraction.
2. If implementation discovers a new unsafe site is required:
   **STOP → BLOCKED** with the exact enumeration and an owner question —
   it is never added silently.
3. If the existing unsafe carve-out can be reused without new sites
   (e.g., reusing nexa-tls/nexa-net primitives), proceed within cap
   97/37.
4. `unsafe_inventory.py --check` must stay green at **exactly** 97/37
   with zero reclassification (or at the owner-authorized new level if
   the open question is decided in favour of new sites).
5. PD-3 disposition per site unchanged; PD-2/PD-11/PD-14 preserved; PD-18's
   ≤ 99/37 ceiling is **not** widened by this decision.
6. SECURITY_REVIEW.md untouched in this slice (impl-5 gate).

**Open question (blocks implementation):** ADR-0053 decision 7 /
design §5.2 mandate the `Sec-WebSocket-Accept` key as
`base64(sha1(key + GUID))` computed with **system OpenSSL**
(`EVP_sha1` + one-shot digest via the `nexa-tls::sys` boundary) —
"no in-tree SHA-1, no new vendored dependency … ≤ 2 bounded extern
sites under the same carve-out." `runtime/nexa-tls/src/sys.rs` declares
no SHA-1/EVP symbols today, so the conformant implementation requires
new bounded `extern "C"` sites (and one calling `unsafe` block). That
conflicts with this PD's zero-new-site cap, and adding any such site is
exactly the STOP → BLOCKED case. Options for the owner:

- **(i)** Authorize the ≤ 2 bounded `extern_c` sites (`EVP_sha1`,
  `EVP_Digest`) plus one `unsafe_block` call site in `nexa-tls` per
  ADR-0053 as written; inventory 97 → ~100/37 (consumes and likely
  exceeds the PD-18 ≤ 99/37 ceiling — owner must also re-affirm or
  re-baseline PD-18).
- **(ii)** Authorize a minimal in-tree safe-Rust SHA-1 in
  `runtime/nexa-http` (zero unsafe, zero deps; FIPS 180-1 vectors in
  tests) via an ADR-0053 decision-7 amendment recording the vehicle
  change; inventory unchanged at 97/37; “no in-tree SHA-1” wording is
  amended.
- **(iii)** Defer the WebSocket slice until the owner provides a
  different resolution.

**Revisit criteria.** Owner decision on the open question above.

## PD-23 — WebSocket feature naming follows the design (`ws`) (APPROVED)

**Decision (owner-approved, 2026-12-28).** No new owner decision beyond
the design: the WebSocket feature is named **`ws`**, exactly as
`docs/architecture/PHASE_13_13B_DESIGN.md` §8 specifies ("WebSocket
minimal server behind `ws` feature"; allowlist `runtime/nexa-http`
(+`ws` feature)). It is orthogonal to the `tls` feature:
`--features ws` for plain WebSocket, `--features tls,ws` for WSS-style
composition (WS over the TLS path on the same port); no combined alias,
no other name invented. If the design were silent on naming this PD
would be that proposal; it is not — the design is followed verbatim.

## PD-24 — mTLS enforcement from 13B-impl-2 stays as fixed (APPROVED)

**Decision (owner-approved, 2026-12-28).** The impl-2 fix —
server-side `SSL_VERIFY_PEER | SSL_VERIFY_FAIL_IF_NO_PEER_CERT`
(cert-less clients abort the handshake) — remains the contract for
impl-3 and later. It is **not** re-opened and **not** re-verified in
impl-3. If any WebSocket work touches TLS paths and any regression in
mTLS behavior is observed: **STOP → BLOCKED** with the exact
reproduction. WS-specific verification (accept-key, handshake matrix,
frame vectors) is new coverage; the mTLS contract is owned by ADR-0054 /
the impl-2 report and is out of scope for re-audit here.

## Non-effects of this record (PD-21 … PD-24)

- No OPEN OQ is resolved (none expected). No existing PD is amended
  (PD-2/PD-11/PD-14/PD-18 wording preserved verbatim).
- `v0.1.0-rc.1` (`9d9814b`) untouched; `SECURITY_REVIEW.md` untouched
  (impl-5 gate); frozen parser/sema/HIR untouched.
- 13B-impl-4 (HTTP reactor transport, per the commission's numbering) and
  13B-impl-5 (closure) remain unauthorized.
- PD-22's zero-new-site cap does **not** authorize any new unsafe site;
  it forecloses adding them without an owner decision.

---

## PD-25 — WebSocket handshake SHA-1: minimal in-tree safe-Rust (option (ii) chosen) (APPROVED)

**Decision (owner-approved, 2026-12-28).** The PD-22 open question is
resolved: the WebSocket handshake's `Sec-WebSocket-Accept` key
(`base64(sha1(key + GUID))` per RFC 6455) is computed with a **minimal
in-tree safe-Rust SHA-1** (FIPS 180-4 test vectors), used **only** for
the RFC 6455 nonce-accept computation. This is the owner-chosen
resolution of the STOP → BLOCKED raised in the 13B-impl-3 session
(ADR-0053 decision 7's “no in-tree SHA-1” is amended accordingly —
see the ADR-0053 status line; the amendment text is quoted verbatim
there).

**Rationale (owner-stated).**

1. **Architectural separation.** TLS is opt-in (`--features tls`).
   WS over plain TCP must work without OpenSSL being linked. Coupling
   the WS handshake to `nexa-tls::sys` would create an unwanted TLS
   dependency for plain WS, violating Contract §6 (modular optional
   capabilities).
2. **Zero new unsafe sites.** The inventory stays at **97 sites /
   37 crates**; PD-22 (zero new for impl-3) and PD-18 (≤ 99/37) are
   both satisfied without a cap raise.
3. **SHA-1 here is a nonce mixer, not a security primitive.** Collision
   resistance is irrelevant in the RFC 6455 accept computation; WS
   security comes from TLS or from handshake design (masking, framing).
   Implementing SHA-1 with FIPS 180-4 test vectors is complete for this
   use.
4. **Fact correction, not a crypto-policy change.** ADR-0053 decision
   7's “no in-tree SHA-1” was written assuming OpenSSL SHA-1 was
   already declared in `nexa-tls::sys`; it is not — the boundary has no
   SHA-1/EVP symbols. This exception is **scoped to SHA-1 for the WS
   handshake only**. Any future in-tree cryptography (SHA-256, HMAC,
   etc.) requires a separate ADR and owner sign-off.

**Requirements, all binding.**

1. The in-tree SHA-1 lives behind the `ws` feature; `nexa-http` stays
   `#![forbid(unsafe_code)]`. SHA-1 is used **only** for the RFC 6455
   accept computation; no other in-tree crypto is authorized by this PD.
2. PD-22's zero-new-site cap stands; `unsafe_inventory.py --check` must
   remain green at exactly 97/37.
3. No new `crates.io` dependency (PD-7); `Cargo.lock` unchanged.
4. ADR-0053 decision 7 wording is amended as specified by the owner
   (see ADR-0053 status/decision 7); PD-25 + that amendment are the
   complete authorization. The SECURITY_REVIEW.md boundary table remains
   the impl-5 gate (untouched).
5. If implementation discovers any need beyond this scope (e.g., a new
   unsafe site, a need for SHA-256/HMAC/other crypto, or coupling WS to
   the TLS boundary): **STOP → BLOCKED** with exact enumeration + owner
   question.

**Revisit criteria.** Any use of in-tree crypto outside the WS
handshake accept computation; any new unsafe site; any new crate.

## Non-effects of this record (PD-25)

- No OPEN OQ is resolved. No existing PD is amended (PD-2/PD-11/PD-14/
  PD-18 wording preserved verbatim). `v0.1.0-rc.1` (`9d9814b`) untouched.
- 13B-impl-4 (HTTP reactor transport, per the commission's numbering) and
  13B-impl-5 (closure) remain unauthorized.
- PD-21 (CI feature-enablement deferred to impl-5) unchanged: WS feature
  flags are **not** enabled in CI in impl-3; local WS verification only.
---

## PD-26 — Design §5.2 magic-GUID erratum ratified (APPROVED)

**Decision (owner-approved, 2026-12-29).** `PHASE_13_13B_DESIGN.md`
§5.2 printed the WebSocket handshake accept formula as

```
Sec-WebSocket-Accept: base64(sha1(key + "258EAFA5-E914-47DA-95CA-5AB5A6C58437"))
```

That GUID is misprinted. **RFC 6455 §1.3 defines
`258EAFA5-E914-47DA-95CA-C5AB0DC85B11`**, and only that value reproduces
the RFC's worked example (`Sec-WebSocket-Key:
dGhlIHNhbXBsZSBub25jZQ==` → `Sec-WebSocket-Accept:
s3pPLMBiTxaQ9kYGzzhZRbK+xOo=`). Verified in the 13B-impl-3 session
against two independent implementations (`printf … | sha1sum`, python3
`hashlib`/`base64`): the RFC value reproduces the worked accept key
exactly; the design value reproduces neither.

1. **impl-3 implemented the RFC 6455 formula** (the behaviorally correct
   reading, consistent with the design's own §5.6 gates and with
   "RFC 6455 handshake" as the stated scope). The 134-test WS suite
   (conformance vectors, RFC worked accept key) is green against the
   RFC value. This is a **documentation-only erratum**: no constant or
   formula in code was wrong, and no behavior changed under this PD.
2. `docs/architecture/PHASE_13_13B_DESIGN.md` §5.2 is **amended in the
   same commit as this PD** with the corrected GUID and a pointer to
   this decision; the superseded SHA-1 vehicle sentence in §5.2
   ("system OpenSSL … ≤ 2 new bounded extern sites") is marked as
   superseded by PD-25 / the ADR-0053 decision-7 amendment, in the same
   commit. The design document is otherwise untouched.
3. The `Sec-WebSocket-Accept` computation remains pinned by the RFC
   worked-example vector in the WS feature suite and by
   `runtime/nexa-http/src/ws/mod.rs`'s `WS_ACCEPT_GUID` constant; no
   other consumer of the GUID exists.

**Revisit criteria.** A future design revision re-deriving the
handshake from the design text rather than the RFC would silently
re-introduce the misprint; any change to `WS_ACCEPT_GUID` or to the
§5.6 conformance expectations re-opens this PD.

## Non-effects of this record (PD-26)

- No OPEN OQ is resolved. No existing PD is amended (PD-2/PD-11/PD-14/
  PD-18…PD-25 wording preserved verbatim).
- `v0.1.0-rc.1` (`9d9814b`) untouched; frozen parser/sema/HIR untouched.
- 13B-impl-4 (HTTP reactor transport) and 13B-impl-5 (closure) proceed
  per their own commissions; PD-21 (CI feature-enablement deferred to
  impl-5) is unchanged — the `ws` feature suite remains local evidence
  only.

---

## PD-27 — CI feature-enablement pattern for 13B (APPROVED)

**Decision (owner-approved, 2026-12-30, effective this session — 13B-impl-5).**
PD-21 deferred `ws`, `tls` and `reactor` feature-enablement in CI to
13B-impl-5. The owner pre-approves the **pattern** for that enablement,
recorded here before any CI run is awaited:

1. **A new opt-in CI job** (`feature-enabled-13b`, display name
   `Feature-enabled 13B (tls, ws, reactor) — feature suites (1.100.1)`),
   in `.github/workflows/ci.yml`, running the feature-gated suites with
   the same pinned toolchain as the OQ-1 / 13B sessions
   (`1.100.1`). It runs, with default features **not** touched:
   - `cargo test -p nexa-http --features reactor`
   - `cargo test -p nexa-http --features ws`
   - `cargo test -p nexa-http --features tls`
   - `cargo test -p nexa-http --features tls,ws,reactor`
2. **Default jobs are not contaminated.** `OQ-1` (1.100.1), `MSRV floor`
   (1.97.0), `Docs, Links & Phase 1-2 Spikes`, `Interop`, `Android 9G`
   and `Release Gates` keep their current feature scope (default). The
   default workspace behavior is unchanged; feature enablement is
   additive only.
3. **Feature-enabled job failures are real.** No `continue-on-error`,
   no skip-on-failure, no `if: always()` swallowing. If the runner
   lacks system OpenSSL 3, the job must fail with the exact error
   (`TlsError::Unavailable` / linker error) — not fake green. If the
   runner turns out to lack OpenSSL, the exact blocker is recorded in
   the 13B-impl-5 report as a documented limitation (impl-5 may then
   be `PASSED_WITH_DOCUMENTED_LIMITATIONS` if CI observation is the
   only pending item); the workflow diff itself is still committed in
   this session.
4. **MSRV floor not widened for 13B features.** 1.97.0 remains the
   default-features MSRV gate; the feature-enabled job uses 1.100.1
   only (mixed feature × MSRV matrix is not in this scope).
5. **No product code changes** in this PD's scope — workflow file and
   docs only. `PD-21` is superseded by this PD for CI feature-enablement
   (its deferral is consumed); `PD-21`'s recorded history stands.
6. kqueue remains out of CI (PD-17, design-only/unverified); no macOS
   runner is introduced. No new CI triggers, no matrix expansion beyond
   the four feature combinations above.

**Revisit criteria.** Runner image no longer ships OpenSSL 3 (job fails
loudly; owner decides on `libssl-dev` install step vs documented
limitation); any default-job gains feature flags (forbidden); any
13C/13D feature requests CI enablement (separate PD).

## Non-effects of this record (PD-27)

- No OPEN OQ is resolved. No existing PD is amended (PD-2/PD-11/PD-14/
  PD-18…PD-26 wording preserved verbatim). `v0.1.0-rc.1` (`9d9814b`)
  untouched; frozen parser/sema/HIR untouched.
- kqueue verification (PD-17) remains blocked-resource. No benchmark
  claims (13H deferral recorded separately).

---

## PD-28 — ADR supersession finalization for 13B (APPROVED)

**Decision (owner-approved, 2026-12-30, effective this session — 13B-impl-5).**
ADR-0053 was Proposed → Accepted piecewise (impl-1…4). This session
finalizes the supersession for the 13B scope exactly as follows:

1. **ADR-0019 (Async I/O policy): superseded in full by ADR-0053** —
   status line becomes `Superseded by ADR-0053 (13B; 2026-12-30)`;
   the document is retained (never deleted) with a successor pointer.
   Its policy statements are superseded by the ADR-0053 I/O model for
   the 13B scope (opt-in reactor alongside mandatory blocking
   fallback).
2. **ADR-0018 §1 (thread-per-connection as the *only* server model):
   superseded by ADR-0053 for §1 only** — status line carries the
   precise supersession note; **all other sections of ADR-0018 stand
   unchanged** (notably §2 measurement methodology).
3. **ADR-0053: status → Accepted (full 13B scope, 2026-12-30)** —
   the umbrella records final acceptance covering exactly the 13B
   reactor + TLS + WebSocket slices (13B-impl-1…4) plus the impl-5
   closure (supersession recording, SECURITY_REVIEW boundary table,
   CI feature-enablement per PD-27, ≥10-minute soak + parity evidence).
   Remaining recorded limitations: kqueue design-only/unverified
   (PD-17); no data-plane reactor for TLS records (impl-4 note);
   TLS-on-reactor out of scope; no throughput-superiority claim
   (13H); PD-25 in-tree SHA-1 scoped to the WS handshake.
   **Acceptance does NOT extend beyond 13B** (no 13C/13D, no
   13B-impl-5 post-closure work, no default flip — PD-19 unchanged).
4. **ADR index** (`docs/decisions/README.md`) updated for the three
   status changes; no other ADR status is touched.
5. ADR-0054 remains Accepted for impl-2 scope only (unchanged); the
   PD-20 record stands. PD-25/PD-26 records stand.

**Revisit criteria.** Any extension of acceptance beyond 13B (13C/13D
or elsewhere); any default flip (PD-19 ADR required); any attempt to
delete or falsify the superseded ADRs (forbidden — supersession is
recorded, not erased).

## Non-effects of this record (PD-28)

- No OPEN OQ is resolved. No existing PD is amended (PD-2/PD-11/PD-14/
  PD-18…PD-27 wording preserved verbatim). `v0.1.0-rc.1` (`9d9814b`)
  untouched; frozen parser/sema/HIR untouched.
- The 13B closure audit report is a separate, next owner-commissioned
  session and is **not** authorized or produced here.

## PD-29 — Narrow PD-11 lift: E0801 for `nxr_async::sleep` under `provides_ui()` (13C-pending-future-impl-1)

**Decision (owner-approved, 2026-12-29).** The `E0801` rejection is
removed **solely** for the `nxr_async::sleep` builtin call path, only
when the build profile satisfies `provides_ui()` (i.e. the `nxr-async` /
`nxr-ui` profile used by UI applications). The exact authorized change
is recorded in ADR-0055 as accepted for impl-1 scope only: MIR maps
`nxr_async::sleep(duration)` to the new `RuntimeOp::Timer`, codegen-C
emits the timer-future frame, and the UI pump advances deadlines at the
head of each task turn. Everything else in the E0801 family is
preserved verbatim: `nxr-core` (or any profile without `provides_ui()`)
still rejects the call; every other `nxr_async::*` symbol (channels and
all others) keeps `RuntimeOp::UnsupportedProfile`/E0801; async blocks,
async handlers (those are impl-2 / PD-30), `Suspend` outside a frame,
and every non-async unsupported construct keep E0801 unchanged.

**Scope.** MIR/codegen/runtime only. **Not** a parser/sema/HIR lift
(frozen allowlist NONE, confirmed). **Not** a blanket PD-11 lift;
PD-11 default preserved for everything not named in this record.

**Revisit criteria.** Any scope extension (new symbols, new profiles,
the reactor path, I/O readiness futures) requires its own ADR and PD;
any parser/sema/HIR edit requires the freeze-lift framework; impl-1
evidence that suspension is not suspendable correctly → STOP → new
narrow ADR or BLOCKED.

## Non-effects of this record (PD-29)

- PD-2/PD-11/PD-14/PD-18…PD-28 wording preserved verbatim; PD-11 lifted
  only for the exact scope named above. `v0.1.0-rc.1` (`9d9814b`)
  untouched; no OPEN OQ is resolved; no new dependency; no new unsafe.
- ADR-0055 acceptance is recorded in its own file (impl-1 scope only).

## PD-30 — Narrow PD-11 lift recorded now, applied in impl-2: E0801 for rule-H handler frames (13C-pending-future-impl-2)

**Decision (owner-approved, 2026-12-29; RECORDED NOW, NOT APPLIED in
impl-1).** The `E0801` rejection for the rule-H async handler path —
closures/assoc calls routed to `Handler::new_async` whose body frame is
constructed from the closure capture set — is lifted for `provides_ui()`
profiles only, effective when ADR-0056 is accepted at impl-2. Scope,
when applied: MIR constructs `async_frame` for closure expr functions
whose return type is `Ty::Future(_)`; codegen-C emits frames via the
existing `emit_async_fn` path; event dispatch spawns the handler frame
on the owning instance's task scope; `Provides_ui()` profiles only.
`nxr-core` E0801 is preserved verbatim; standalone async-block values
remain rejected; `Handler::new` unchanged; sync dispatch unchanged.

**Scope.** MIR/codegen/runtime; frozen allowlist NONE (any HIR/sema/
parser discovery during impl-2 ⇒ STOP → new narrow ADR; PD-30 does NOT
authorize it).

**Revisit criteria.** Impl-2 findings contradicting the frame design;
acceptance failure of ADR-0056; any widening beyond rule-H handler
frames.

## Non-effects of this record (PD-30)

- Nothing is applied by this record. ADR-0056 remains **Proposed** until
  impl-2's acceptance step. PD-2/PD-11/PD-14/PD-18…PD-29 preserved
  verbatim. `v0.1.0-rc.1` (`9d9814b`) untouched.

## PD-31 — 13C scope ratification: Option A Send scope, OQ-UI-20 deferral, impl-3 deferred, timer semantics, closure separation (13C-pending-future)

**Decision (owner-approved, 2026-12-29).** Four scope points for the
13C-pending-future cycle, ratifying the design report §5 list:

1. **Send = Option A (extended).** Single-threaded UI-executor confinement
   for all futures/closures in this milestone (timer frames, `ui::spawn`,
   `Handler::new_async` frames); no `Send` bound added anywhere; E0603
   keeps its meaning, code and enforcement unchanged; `State<T>` /
   `Handler<E>` / `ui::Context` captures remain legal exactly as in sync
   handlers; **X-29 remains OPEN/BLOCKED and unchanged**; full Core
   `Send` classification is post-13C; Option C (closure-to-spawn handoff
   predicate) is designed in ADR-0057 companion material and stays
   **unscheduled** (no handoff builtin exists). ADR-0057 is accepted as
   docs-only ratification (no code change).
2. **OQ-UI-20 = DEFERRED (unresolved).** First-class async state is not
   in v0.1; enum-backed `State<T>` (`Loading`/`Ready(T)`/`Failed(E)`)
   plus `ui::spawn` remains the only supported async-state pattern;
   `Future<T>` stays unnameable (E0101); no `async state` syntax,
   initializer, or payload contract may be added by any implementation in
   this milestone. Revisit criteria: (a) MVP sample evidence that the
   enum pattern fails a real requirement; (b) a Compact/Pro grammar
   proposal with its own freeze-lift ADRs (UI_LANGUAGE §2/§3,
   STATE_MODEL §9); (c) cancellation/error/`ui::run` semantics specified.
3. **impl-3 (reactor-bridged I/O readiness futures) = DEFERRED.** Not
   part of 13C this cycle; timer-only first ship preserved; any future
   I/O-ready work requires a separate owner commission and, if builtins
   are added, their own ADR + PD-7 analysis. impl-1 touches no reactor.
4. **Timer semantics (approved as designed).** Deadlines advance at the
   head of each UI task turn (pump-turn advancement);
   `CLOCK_MONOTONIC`; a `sleep(d)` await returns READY **never before**
   the first tick whose start ≥ armed deadline; `sleep(0)` returns READY
   on the current tick; no sub-tick precision is promised; suspended
   frames are drained exactly once with the instance scope on unmount.
   Handler re-entrancy semantics (second event ⇒ second task; no
   superseding) are **deferred to impl-2**. Closure audit is a separate
   owner-commissioned session (not bundled into any impl session).

**Revisit criteria.** Any implementation deviating from the timer
semantics above; any new OQ forced by impl evidence; any attempt to
resolve OQ-UI-20 or X-29 without a dedicated commission.

## Non-effects of this record (PD-31)

- No OPEN OQ is resolved. No CODE changes from this record (docs-only).
  PD-2/PD-11/PD-14/PD-17/PD-19/PD-25/PD-27/PD-29/PD-30 wording
  preserved verbatim. `v0.1.0-rc.1` (`9d9814b`) untouched; frozen
  parser/sema/HIR untouched.

## PD-32 — ADR-0056 accepted for impl-2 scope only: E0801 lifted for rule-H handler frames (13C-pending-future-impl-2)

**Decision (owner-approved, 2026-12-29).** ADR-0056 is **Accepted for the
impl-2 scope only** and PD-30 is **applied now**. The `E0801` rejection
is removed **solely** for the `Handler::new_async` path — closures routed
by HIR rule H to `Handler::new_async` (closures whose return type is
`Future(_)`, and the `async move { … }` block that is their body) — only
when the build profile satisfies `provides_ui()`. Concretely: MIR
constructs `async_frame` for the async-block expr function produced under
such a closure; codegen-C emits the frame via the existing
`emit_async_fn` path; event dispatch spawns the frame on the owning
instance's task scope. **`nxr-core` E0801 is preserved verbatim** (any
profile without `provides_ui()`, including the async-handler path;
`native_tests.rs` L663-class pins stay green untargeted). **Async
blocks reached outside the impl-2 vehicle set remain E0801** (PD-34).
`Handler::new` unchanged; sync dispatch byte-identical by construction.

**Scope.** MIR/codegen/runtime only. Frozen allowlist NONE — no
parser/sema/HIR edit is authorized by this record; any discovery that
one is required ⇒ STOP → new narrow ADR. PD-30's narrow-lift default is
preserved for everything not named here.

**Revisit criteria.** Any widening beyond handler frames/vehicles; any
change under `nxr-core`; any acceptance failure of the impl-2 evidence.

## Non-effects of this record (PD-32)

- Nothing else is lifted. `v0.1.0-rc.1` (`9d9814b`) untouched. No OPEN
  OQ is resolved. X-29 stays OPEN/BLOCKED (PD-31; ADR-0057 unchanged).
  No new dependency; no new unsafe (PD-35).

## PD-33 — Handler re-entrancy, ordering and cancellation ratified as designed (13C-pending-future-impl-2)

**Decision (owner-approved, 2026-12-29).** The handler semantics in
PHASE_13_13C_PENDING_FUTURE_DESIGN.md §4/§4.2/§5, ADR-0056 Decision 4 and
STATE_MODEL §9/§7.4 are ratified **as written** for impl-2:

1. **Invocation is by spawn, not inline call.** On event fire, an
   async-labeled erased handler entry **spawns** its frame on the owning
   component instance's task scope; the frame is polled on the next
   task turn, never inline inside the dispatch. Synchronous handlers
   (`Handler::new`) are unchanged.
2. **Re-entrancy: second event ⇒ second task; no superseding.** If the
   handler is fired while a previous invocation's task is pending, a
   **second** task is spawned. Cancellation of the earlier task by the
   later one does not happen and is not authorized; staleness
   management is the author's generation-counter idiom (STATE_MODEL
   §7.4.5/§9). Handler tasks of one instance are not serialized.
3. **Ordering vs sync handlers.** A click dispatched in a frame invokes
   synchronous handlers inline during dispatch (as today); an async
   handler body runs no earlier than the next task turn. State writes
   from the async handler are accepted immediately (UI-executor rule)
   and become visible at the next re-render; no new ordering guarantee
   beyond "run-to-completion per task, per STATE_MODEL §7.4.3" is
   added.
4. **Cancellation on component unmount.** When the instance disappears
   from the committed tree, its scope is cancelled before `on unmount`
   runs (STATE_MODEL §7.4.2); handler frames spawned on that scope are
   cancelled exactly like `ui::spawn` frames — the cancelled poll
   returns READY without running the body, and the frame is dropped
   **exactly once**. A detached instance's pending handler does not
   write visible state and does not leak (ASan/LSan clean).
5. **UI-executor confinement.** Handler frames poll and drop on the UI
   executor only; no worker thread ever polls, drops or schedules one;
   no `Send` bound is added anywhere; captures that are `!Send`
   (`State<T>`, `Handler<E>`, `ui::Context`) remain legal exactly as in
   synchronous handlers (ADR-0057 / PD-31 Option A extended; E0603
   unchanged; X-29 OPEN/BLOCKED).

**Non-effects of this record (PD-33).** No semantics beyond the design
is invented, narrowed or strengthened; no new diagnostics; no Ser
Send-checking anywhere; no change to `ui::spawn` (works today, unchanged).

## PD-34 — Async blocks scope boundary ratified: handler path and `ui::spawn` lowering vehicles only (13C-pending-future-impl-2)

**Decision (owner-approved, 2026-12-29).** impl-2 enables **general**
async blocks **not at all**. The only async-block lowering vehicle
unlocked by this milestone is:

1. the async-block body of a rule-H handler closure (a closure whose
   return type is `Future(_)`, created under `Handler::new_async`), and
2. an async-block passed **directly as the argument** of
   `ui::spawn(async move { … })` / `ui::__spawn(__ctx, <async block>)`.

Concretely: MIR lowers `HirExprKind::AsyncBlock` to an async-block expr
function with `async_frame` only in those two vehicle contexts;
`Handler::new_async` lowers to the new `RuntimeOp::UiHandlerNewAsync`
instead of `UnsupportedProfile`. **Everything else stays E0801**,
including: async blocks bound to ordinary `let` bindings, async blocks
inside named `async fn` bodies, async blocks passed to user functions,
async closures in non-vehicle positions, and every construct rejected
today. `Suspend` outside a frame is still rejected (the
`Suspend`-outside-frame check is retained verbatim). Standalone
async-block values remain impossible to name (`Future<T>` unnameable,
E0101 preserved). This boundary is a documented limitation for a future
impl slice, not a defect; impl-3 remains deferred (PD-31).

**Revisit criteria.** Any widening of the vehicle set requires its own
commission and ADR; this record does not authorize one.

## Non-effects of this record (PD-34)

- OQ-UI-20 remains DEFERRED (PD-31); no async-state syntax, initializer
  or payload contract is introduced. `Future<T>` stays unnameable. No
  parser/sema/HIR edit.

## PD-35 — Impl-2 verification posture and preserved registers (13C-pending-future-impl-2)

**Decision (owner-approved, 2026-12-29).** The impl-2 verification and
preservation contract:

- **Baselines re-verified before implementation** (2026-12-29, on
  `arena/7debe82d-nexa` @ `8c2c754`): workspace `cargo test --workspace`
  (1.100.1) = **1365 passed / 0 failed**; feature-enabled 13B suites
  unchanged: reactor 84/0, ws 134/0, tls 89/0, tls+ws+reactor 158/0;
  `unsafe_inventory.py --check` = **97 sites / 37 crates OK**. Local
  toolchain posture: 1.100.1 from PyPI wheels (`rustc-bin`, per
  docs/tooling/SANDBOX_RUST_SETUP.md); MSRV 1.97.0 remains
  CI-authoritative (owner-accepted posture, unchanged).
- **Unsafe cap 97/37** — expected delta **zero new sites**; the impl-1
  frame primitives (`nx_ui_timer_*`) and the audited `nexa-ui` C surface
  are reused, not extended in `unsafe` Rust. Any new unsafe ⇒ STOP.
- **No new crates.io dependencies** (PD-7; lockfile untouched); no new
  in-tree crypto beyond PD-25; PD-16/PD-17/PD-19/PD-27/PD-28 preserved.
- **No parser/sema/HIR edits** (frozen allowlist NONE); PD-2/PD-14
  (F-12D-04) preserved; PD-9 preserved (`A-12G-07` untouched; PR #49
  open, owner-only merge; `v0.1.0-rc.1` at `9d9814b` untouched).
- **13B items and impl-1 timer semantics are not reopened**; impl-3
  (I/O readiness futures) remains deferred (PD-31); Send classification
  untouched (X-29 OPEN/BLOCKED; ADR-0057; PD-31 Option A extended).
- **KNOWN_LIMITATIONS** reworded in place only after the impl lands
  (as at impl-1); **no OQ rows are resolved**; OQ-UI-20 deferral stays.
- **The 13C-pending-future closure audit is a separate
  owner-commissioned session and is not started here.**

## Non-effects of this record (PD-35)

- No claim beyond the impl-2 evidence; no benchmark or performance
  language (13H deferred); no release or marketing claim; PR #49 and
  the tag unchanged; no recovery-branch access; no weakened or deleted
  tests.


## PD-36 — 13D scope ratification and ADR acceptance for 13D-impl-1 scope only (13D-impl-1)

**Decision (owner-approved, 2026-12-29, 13D-impl-1 commission).** 13D-impl-1
is authorized exactly as scoped in
`docs/architecture/PHASE_13_13D_WEB_RENDERER_DESIGN.md` §12 ("impl-1"):
new crate `runtime/nxr-web` (safe Rust, `cdylib`+`rlib`, workspace member,
`rust-version` 1.97); pull (command-buffer) boundary per ADR-0058 —
wasm exports only, JS painter, zero new crates.io deps (PD-7), zero new
`unsafe` sites (workspace `unsafe_code = "forbid"` inherited; cap stays
97/37, Δ0 expected); additive DisplayList §6.5 glyph-payload serialization
inside `nexa-ui::render::display_list` (non-frozen); Leg-A node
recording-shim goldens + Leg-B host unit tests; golden fixtures for
FillRect/Clip/FocusIndicator/TextPlaceholder/native-slot-fail-closed/v2
transform+opacity balance; deterministic serialization; **no pixel claim in
this environment** (Leg-C disposition is PD-38); no DOM native-leaf
proxy, no input path, no text port, no a11y projection — those are
13D-impl-3/impl-2/impl-4 respectively and are NOT started by this
commission.

**ADR acceptance.** ADR-0058, ADR-0059 and ADR-0060 are accepted **for
13D-impl-1 scope only**. Acceptance authorizes impl-1's slice (boundary,
artifact, painter fail-closed behavior, additive payload, CI jobs) and
nothing beyond it: later slices require their own acceptance in their own
sessions (13B/13C precedent); in particular ADR-0060's per-cluster
`fillText` text port is **not** implemented by impl-1 — impl-1's JS
painter renders `draw_text` fail-closed as a visible labelled placeholder
plus an exported counter (RND-INV-11), and the text port lands in
13D-impl-2 under that slice's own commission.

**Companion decisions (folded here per the brief):**

- (D4) `docs/ui/WEB_RENDERER.md` is **not** created in impl-1; normative
  docs move to `docs/ui/WEB_RENDERER.md` at impl closure (owner decision,
  2026-12-29); the design document remains the design rationale.
- (D5) verify-page/golden fixtures live under `tests/web/fixtures/`
  (accepted as designed); the Android verify-app does not silently switch
  to them in this slice (optional follow-up, owner-gated).
- (D7) the ≤8 MiB artifact budget is **informational** for impl-1 (the
  impl-1 report records the measured `.wasm` size); it is not a gate; no
  font subsetting in v0.1 (accepted as designed).
- (D8) **13C impl-3 (reactor-bridged I/O) and impl-4 (Send
  codification/docs) remain DEFERRED/NOT STARTED** (PD-31); 13D touches
  neither.
- (D9) **Leg-A structural verification is sufficient for impl-1
  sign-off**; pixel verification is CI-authoritative (PD-38); full
  structural + pixel evidence belongs to impl closure.
- Unsafe cap 97/37; Δ0 expected or STOP→BLOCKED with exact enumeration.
  Frozen allowlist **NONE** (no parser/sema/HIR edits); PD-2/PD-11/PD-14
  preserved; tag `v0.1.0-rc.1` (`9d9814b`) unmoved; PR #49 merge stays
  owner-only; `recovery/13c-animations-096042d-drifted` untouched; no
  weakening/deleting tests; no release/marketing/comparative claims;
  13H remains deferred (no benchmark fired); no new in-tree crypto
  beyond PD-25.

**Non-effects of this record (PD-36).** No ADR is accepted beyond
impl-1's slice; no implementation of 13D-impl-2..5; no OQ is resolved
(OQ-UI-20 stays DEFERRED; OQ-RND-* untouched); no gate is removed; no
baseline is waived; PR #49 unchanged.

## PD-37 — Web text port subset and fail-closed placeholder rule ratified as the binding contract (ADR-0060)

**Decision (owner-approved, 2026-12-29, 13D-impl-1 commission).** The
ADR-0060 contract is binding for the web text path: Canvas 2D
per-cluster `fillText` limited to the closed Latin/Greek/Cyrillic LTR
codepoint subset at **engine-computed** integer LU positions (never
`measureText` for geometry); the full cluster string is drawn (ligatures
included); any run outside the subset — or failing admission — renders as
the display list's `TextPlaceholder` (reason `"web-unsupported-script"`),
a visibly distinct placeholder plus a counted diagnostic (RND-INV-11 /
TXT-R-08); **never** a substitute glyph, never tofu, never an empty box;
`metrics_id` mismatch refuses the frame
(`RenderError::MetricsIdMismatch`); OQ-TXT-03 (emoji/CJK) stays out of
scope; TXT-R-03 (no re-shaping) is preserved; no cross-boundary kerning
claim; no font fallback beyond the bundled stack.

**Scope note.** This record ratifies the *rules* plus the additive
§6.5 `DrawText` glyph payload (engine-side, additive, `list_version`
unchanged) that impl-1 carries. Implementing the port (subset
classifier, FontFace loading, painter path, ligature fixtures) is
**13D-impl-2**, gated on that session's own commission; nothing in this
record starts it. Impl-1's painter fail-closes `draw_text` as a
labelled placeholder + counter until impl-2 lands, by design.

**Non-effects of this record (PD-37).** No font changes; no metrics
identity change; no TXT-R change; no claim about cross-engine drift; no
OQ resolution.

## PD-38 — CI web job shape and Leg-C (pixel) disposition: CI-authoritative, Playwright + headless Chromium (13D-impl-1)

**Decision (owner-approved, 2026-12-29, 13D-impl-1 commission).** Two CI
additions are committed **docs-first** (this record) ahead of the
implementation:

1. **Wasm leg (D2).** The pinned 1.100.1 CI job (or a dedicated web job)
   installs the `wasm32-unknown-unknown` std via `rustup target add` and
   runs `cargo check`/`cargo build --release --target
   wasm32-unknown-unknown -p nxr-web --locked`. The 1.100.1 PyPI wheels
   carry no wasm std; CI (with network) is the authority for the 1.100.1
   wasm leg. The local 1.97.0 wheel (which does ship the std) remains the
   local verification posture; `rust-toolchain.toml` unchanged; OQ-1
   untouched.
2. **Pixel leg (D3).** A CI job builds the wasm artifact, assembles the
   verify page, installs pinned `playwright` + headless Chromium in CI
   (GitHub-hosted runners have network; this sandbox does not) and runs
   deterministic pixel assertions at chosen integer-pixel coordinates
   (FillRect/clip/opacity paths only — **no font rasterization
   assertions** in v0.1) plus a screenshot artifact. **CI is the
   authoritative observer of the pixel gate**, exactly as the Android
   emulator legs are observed in CI. No local pixel claim is made:
   node-canvas does not install here (prebuild/header TLS unreachable,
   observed 2026-12-29); jsdom rasterizes nothing; no browser exists in
   the sandbox.
3. **Recording-shim leg (Leg A).** A zero-dependency `node --test` job
   (new `13D web (recording-shim)` job) replays committed fixture
   artifacts through the painter against a hand-written recording canvas
   and asserts the recorded op stream — sufficient for impl-1 sign-off
   per PD-36 (D9).

**If the Playwright/Chromium job cannot provision in CI** (network,
missing system deps, or pin drift): the job is **not** weakened, not
`continue-on-error`'d, and no pixel evidence is fabricated — the failure
is recorded honestly and the pixel gate is reported **UNMET**
(`PASSED_WITH_DOCUMENTED_LIMITATIONS`) with the owner re-deciding. No
local run substitutes.

`tests/web/package.json` may pin `playwright` as a devDependency
(CI-side only); package-lock committed if resolvable; PD-7 and the
byte-identical `Cargo.lock` are preserved by this record (npm devDeps are
not crates.io deps).

**Non-effects of this record (PD-38).** No release/packaging of the
wasm artifact (PD-6/PD-1); no claim of pixel parity anywhere; no change
to existing CI jobs' semantics except the additive wasm target install;
no weakening of existing gates.

## PD-39 — Plan §5.13D "node-canvas or a DOM-shim" clause satisfied by Leg A for v0.1 (13D-impl-1)

**Decision (owner-approved, 2026-12-29, 13D-impl-1 commission).** The
plan §5.13D "headless smoke in CI (node-canvas or a DOM-shim —
availability checked in the first step; absence is `BLOCKED-resource`,
not a stub)" clause is satisfied for v0.1 by **Leg A** (the recording
shim, PD-38 §3) together with the **PD-38 §2** disposition of the pixel
leg (CI-observed Playwright/Chromium or honestly-UNMET). **No jsdom /
DOM-shim leg is proposed or required for v0.1**: it would add no
measurable signal beyond Leg A goldens and the PD-38 pixel leg, and the
DOM native-leaf overlay is exercised fail-closed in Leg A (unknown
proxy ⇒ hard diagnostic/placeholder counter) until the impl-3 DOM
embedding lands. A future DOM-structure leg requires its own owner
commission and PD record.

**Non-effects of this record (PD-39).** The plan's pixel exit gate is
unaffected (PD-38 rules); the recording-shim leg does not waive any
existing test or gate; no OQ is resolved; this is not a parity claim.
## PD-40 — Unsafe inventory cap ratification: 97/37 → 104/38 (13D-impl-1)

**Decision (owner-approved, 2026-12-30, 13D-impl-1 recovery commission).** The
unsafe inventory cap is ratified at **104 sites / 38 crates**, superseding the
97/37 figure quoted by the 13D design (§2.5/§6/§9), ADR-0058 clause 5, ADR-0059
clause 9 and guardrail note, and this register's earlier PD-36 wording
("expected delta zero new sites"). The delta is exactly **+7 `extern_c`
scanner-counted FFI export symbols** (`#[unsafe(no_mangle)] pub extern "C" fn
nxr_web_*` in `runtime/nxr-web/src/ffi.rs`): 0 `unsafe` blocks, 0 `unsafe fn`,
0 `unsafe impl`, 0 unsafe operations of any kind. The crate keeps
`#![forbid(unsafe_code)]`; the workspace `unsafe_code = "forbid"` lint is
unchanged. `runtime/nxr-web` is added to the `crates` map in
`tools/security/unsafe_baseline.json` as `forbid` (crate count 37 → 38).

**Rationale.** The 13D design (line 108/113) claimed "zero new unsafe sites by
construction (cap stays 97/37 — not consumed)" based on the absence of
`extern "C" {}` import blocks. The repository scanner
(`tools/security/unsafe_inventory.py`) counts **any** `extern "C"` item —
export definitions included — exactly as it already counts the 5 JNI export
symbols in `runtime/nexa-ui-android` (baselined as `bounded`/`accepted`).
Implementation surfaced the conflict; the owner resolved it in this record,
not by weakening the gate.

**Why this is not a posture change.** (i) Zero new unsafe operations — the 7
sites are ABI export symbols with safe bodies; (ii) precedent-exact: the
cap already includes the 5 JNI exports the same way; (iii) the crate is
mechanically forbidden from ever containing unsafe; (iv) the JS host pulls
bytes from WASM before each subsequent call — no retained pointers (bounded
host contract, PD-41); (v) CI gate (`unsafe_inventory.py --check`) stays
enforced, now at 104/38.

**Non-effects.** No existing site record is modified except by the additive
baseline update (7 new records, PD-41). PD-18's "97/37" wording elsewhere in
this register is historical and is superseded by this PD for all future
13D work. PD-11 default preserved; PD-14 triggers preserved; PD-25 untouched;
no new crates.io deps (PD-7); no frozen parser/sema/HIR edits.

**Non-claims.** This is a bookkeeping correction ratified by the owner, not
evidence of new risk admitted, not a weakening of any gate, and not a basis
for any future cap extension.

## PD-41 — "FFI export" class formalized for WASM/JNI boundary exports (13D-impl-1)

**Decision (owner-approved, 2026-12-30).** The class used for ABI export
symbols that contain no unsafe operations is formalized as **FFI export**
(scanner kind `extern_c`; record `class: bounded`, `disposition: accepted`).
Each member carries the bounded host contract: **the host pulls the bytes
(frame artifact / error string) out of WASM linear memory before the next
export call; no pointers are retained across calls; single-threaded wasm;
no JS-visible shared state beyond the one exported `memory`.**

Members after this commit: the 5 JNI exports in `runtime/nexa-ui-android`
(existing baseline, unchanged records) and the 7 wasm exports in
`runtime/nxr-web/src/ffi.rs` (new records: `nxr_web_set_scenario`,
`nxr_web_frame`, `nxr_web_artifact_len`, `nxr_web_artifact_ptr`,
`nxr_web_frame_sequence`, `nxr_web_error_len`, `nxr_web_error_ptr`) — notes
per site: "FFI export (PD-41): host pulls bytes before next call; no retained
pointers; consistent with nexa-ui-android precedent."

**PD-3 disposition (each of the 7 sites).** class `bounded`; disposition
`accepted`; revisit criterion: if the host contract changes (host retains
pointers across calls, streaming with held references, or any new export
appearing), the site is re-classified in its own PD-3 record before merge.
**PD-11 preserved.** No Critical/High results from this class; it adds no
residual-risk acceptance (SECURITY_REVIEW.md §6–§8 unchanged in outcome).

**Non-effects.** No import declarations (`extern "C" {}` blocks) are
authorized by this class; adding one remains STOP → BLOCKED. The scanner is
not modified by this PD (see PD-42).

## PD-42 — Scanner refinement (separate FFI-export kind) deferred: OQ-INV-01 (13D-impl-1)

**Decision (owner-approved, 2026-12-30).** Refining `unsafe_inventory.py` to
emit a distinct `ffi_export` kind (export definitions excluded from the
unsafe-site cap but still scanned and required to carry notes) is recorded
and **deferred** as **OQ-INV-01 (DEFERRED, unresolved, non-blocking)** — a
potential future audit-tool improvement with its own ADR and commission.
It is explicitly NOT done in 13D-impl-1; Option 2 of the recovery commission
was rejected because it would (a) reclassify the 5 baselined JNI records and
move the cap below 97/37 in the opposite direction, and (b) change a shared
audit tool mid-implementation. No action in impl-1 or impl-2. **OQ-INV-01 is a
new deferred register entry; no OPEN OQ is resolved by this record** (OQ-UI-20
stays DEFERRED; OQ-TXT-03 preserved; OQ-RND-* untouched).

**KNOWN_LIMITATIONS.md** carries the matching limitation line (2026-12-30
addendum): the scanner cannot distinguish FFI export definitions from import
declarations by construction; both are counted as `extern_c` sites; the
cap bookkeeping is enforced by the baseline, not by the scanner.

**Non-effects.** `unsafe_inventory.py` byte-identical to its pre-impl-1 state;
`test_unsafe_inventory.py` unchanged; the CI gate remains
`unsafe_inventory.py --check` at 104/38 (PD-40).

## PD-43 — nxr-web crate-local `unsafe_code` lint exception (Android precedent) — PD-40 "forbid" wording corrected (13D-impl-1 recovery)

**Decision (owner-approved, 2026-12-30, 13D-impl-1 recovery commission — Option 1).** PD-40's sentence "The crate keeps `#![forbid(unsafe_code)]`; the workspace `unsafe_code = \"forbid\"` lint is unchanged" is corrected by errata: exported C-ABI symbols in edition 2024 require `#[unsafe(no_mangle)]`, an unsafe attribute that `forbid(unsafe_code)` MUST reject. CI observed the hard errors (rustc: "usage of the unsafe `no_mangle` attribute … note: the lint level is defined here → `runtime/nxr-web/src/lib.rs: #![forbid(unsafe_code)]`", once per site: `ffi.rs` lines 16/24/30/36/42/48/54); the gates "13D web — nxr-web wasm32 release build (1.100.1)" and "13D web (pixel smoke, CI-authoritative)" failed exit 101 while every other gate was green.

The correction applies the Phase 09/10.5i `nexa-ui-android` precedent **byte-for-byte**, scoped to this crate only:

1. crate-local `runtime/nxr-web/Cargo.toml` `[lints.rust]` with `unsafe_code = "allow"` (other workspace lints mirrored verbatim);
2. crate-level `#![deny(unsafe_code)]` in `runtime/nxr-web/src/lib.rs`;
3. `#[allow(unsafe_code)]` on exactly the 7 FFI export sites in `runtime/nxr-web/src/ffi.rs` (`nxr_web_set_scenario`, `nxr_web_frame`, `nxr_web_artifact_len`, `nxr_web_artifact_ptr`, `nxr_web_frame_sequence`, `nxr_web_error_len`, `nxr_web_error_ptr`).

The workspace `unsafe_code = "forbid"` lint is unchanged; every other member keeps `forbid`. Zero unsafe operations are introduced — same posture as the JNI precedent (zero `unsafe {}` blocks, zero raw-pointer dereferences). `UNSAFE_INVENTORY.md` is regenerated with the `runtime/nxr-web` lint status `forbid → deny`; the forbid-class crate count becomes **16/38**; the cap stays **104/38**; the scanner (`tools/security/unsafe_inventory.py`) is unchanged.

**PD-3 disposition.** The 7 FFI export sites keep their PD-41 dispositions unchanged: class bounded, disposition accepted, host pulls the bytes (frame artifact / error string) out of WASM linear memory before the next export call; no pointers retained across calls; single-threaded wasm; revisit criterion unchanged (host contract change ⇒ re-classify before merge). PD-11 preserved. PD-14 preserved. PD-2 (safe-subset wording) preserved. Only the crate-level lint level changed; the 7 site dispositions are unaffected.

**Errata to PD-40 (additive; no history rewrite).** PD-40's "forbid" sentence and its sub-claim "(iii) the crate is mechanically forbidden from ever containing unsafe" were fact errors for edition 2024; the mechanism is the Android-precedent scoped exception above. All other PD-40 content stands verbatim: the cap is 104/38; the 7 sites are `extern_c` FFI export symbols with safe bodies; the cap delta is a bookkeeping correction, not a posture change; the workspace forbid is unchanged; the scanner is unchanged; no new risk admitted; no basis for any future cap extension. `tools/security/unsafe_baseline.json` updates the `crates` map entry `runtime/nxr-web: forbid → deny`; all 104 site records (including the 7) are unchanged; `--check` remains the CI gate, now with the baseline matching the detected status.

**Non-effects.** No new unsafe sites (7 stay 7). No `extern "C" {}` import blocks authorized; adding one remains STOP → BLOCKED. No other crate's lint status changes (17 → 16 forbid-class). Scanner not modified; scanner refinement remains deferred as OQ-INV-01 (PD-42). No frozen parser/sema/HIR edits; no new crates.io deps (PD-7); no history rewrite; no tag changes.

**Numbering note.** This record is PD-43. PD-42 remains the committed 2026-12-30 scanner-refinement deferral (OQ-INV-01, `4e08aaa`) and is untouched. The recovery commission anticipated "PD-42/PD-43"; since PD-42 was already consumed, the option-1 ratification lands as PD-43 per the additive-record convention (same pattern as PD-40's errata landing as dated additive notes rather than rewrites). The design document carries the matching additive errata at the normative lines (boundary item 1, the PD-40 amendment line, §10.2 Leg B, §11.1, §15 item 12).

## PD-44 — Unsafe inventory cap ratification: 104/38 → 106/38 (13D-impl-3)

**Decision (owner-approved, 2026-12-30, 13D-impl-3 commission — Option 1).** The
unsafe inventory cap is ratified at **106 sites / 38 crates**, superseding the
104/38 figure (PD-40 errata) everywhere it is cited, for exactly the two new
`#[unsafe(no_mangle)] pub extern "C" fn` FFI export sites that the
design-mandated `dispatch_event` wasm boundary (ADR-0058 clause 4; design §3.3
point 6, §8, §12 impl-3 row) requires:

1. `nxr_web_event_reserve(len: u32) -> u32` — returns the byte offset of the
   crate's thread-local event-staging buffer for a `len`-byte event write;
   `0` when `len` exceeds the staging capacity or is unusable (fail-visible;
   host refuses to send the event). The host writes the event JSON there
   before the next call; no pointer crosses as an argument; Rust reads only
   its own `thread_local!` buffer.
2. `nxr_web_dispatch_event(len: u32) -> u32` — consumes the first `len` bytes
   of the staged buffer as the event JSON (`click` | `text_edit` | `submit` |
   `focus` | `key`); runs the engine-side path (px→LU via `px_to_lu`; reverse
   paint-order hit test including ADR-0052 v2 inverse translation scopes;
   `dispatch_input`, i.e. ADR-0051 write-then-dispatch for `TextEdit`;
   stale-target discard) and returns an outcome code (`0` no-op, `1` consumed
   + re-frame requested, `2` dropped disabled, `3` stale target discarded,
   `4` bound value not writable, `5` unmapped input, `6` error — the error
   text is available via the existing `nxr_web_error_len`/`nxr_web_error_ptr`
   exports; no third export is introduced).

**PD-3 disposition (both sites).** class `bounded`; disposition `accepted` —
**pre-cedent-exact with the 7 wasm FFI export sites ratified by PD-40/PD-41**:
FFI export symbols with safe bodies, no unsafe operations; the host
(writes/pulls the bytes) interacts with linear memory only before the next
export call; no pointers are retained across calls; single-threaded wasm; no
JS-visible shared state beyond the one exported `memory`. Revisit criterion
(unchanged from PD-40/PD-41): if the host contract changes (host retains
pointers across calls, streaming with held references, or any further export
appearing), the affected site is re-classified in its own PD-3 record before
merge — any additional site beyond these two is STOP → BLOCKED.

**Why this is proportional and non-optional.** `dispatch_event` is mandated by
the accepted design (the event path cannot exist without it; the pull
boundary forbids JS-side hit-testing/dispatch — ADR-0058 clause 4 — and forbids
`extern "C" {}` import blocks — PD-7/design §3.2). No zero-new-site compliant
mechanism exists: by-value integer-only events cannot carry the `TextEdit`
value `String`; overloading the frame-artifact buffer as event staging would
silently change an existing export's documented contract, corrupt artifact
bytes between host polls, and panic (trap) on a hostile `len` instead of
refusing; JS-side decision logic violates ADR-0058 clause 4 outright. The two
sites are the minimum possible (a reserve/offset export plus the dispatcher);
no third export is introduced (dirty/outcome signaling is folded into the
return code; detail text uses the existing error exports).

**Bookkeeping.** `tools/security/unsafe_baseline.json` gains exactly 2
records (`runtime/nxr-web/src/ffi.rs`, kind `extern_c`, class `bounded`,
disposition `accepted`, notes per this record) when the sites land — the
scanner is tree-state-based, so the records and the regenerated
`docs/release/UNSAFE_INVENTORY.md` are committed **in the same atomic commit
as the code** (a docs-only commit cannot carry truthful records for sites not
yet in the tree; the `--check` gate is green at every commit). Crate count
stays **38**; forbid-class stays **16/38**; the workspace
`unsafe_code = "forbid"` lint is unchanged; `runtime/nxr-web` keeps the
PD-43 scoped exception (`deny` + per-site `#[allow(unsafe_code)]` on exactly
the FFI export sites — the two new sites follow the same pattern); the
scanner (`tools/security/unsafe_inventory.py`) is unchanged. **Zero new
unsafe operations of any kind** — both sites are ABI export symbols with safe
bodies.

**Rationale (owner-ratified).** Same class as the 7 already baselined in
PD-40/PD-41; +2 sites for a genuine functional requirement; the rejected
alternatives are genuinely non-viable; PD-40 capped the 7 wasm FFI exports at
104/38 — PD-44 extends the identical posture to 2 more sites of the same
boundary class for the input/DOM slice; the revisit criterion is unchanged.

**Non-effects.** No `extern "C" {}` import blocks authorized (adding one
remains STOP → BLOCKED). No other site's record is modified. The capability
table is unchanged (`native_slots: false` preserved; DOM native leaves are
host-owned overlays, never engine-painted content). OQ-UI-20 (DEFERRED) and
OQ-INV-01 (DEFERRED, non-blocking) are untouched. No frozen parser/sema/HIR
edits; no new crates.io deps (PD-7); `Cargo.lock` untouched; no new in-tree
crypto beyond PD-25; PD-11 (freeze default), PD-14 (F-12D-04), PD-2
(safe-subset wording), PD-19 (thread-per-connection), PD-17 (kqueue)
preserved. PR #49 merge remains owner-only; `v0.1.0-rc.1` tag unmoved; the
recovery branch untouched. Not a release/marketing/comparative claim.

## PD-45 — 13F scope ratification: ADR-0061/0062/0063 accepted for 13F-impl-1 scope only (X11-first desktop renderer)

**Decision (owner-approved, 2026-12-31, 13F-impl-1 commission — pre-approval F1/F2/F3/F7/F8/F9/F13/F14).** ADR-0061 (Linux display subsystem — X11-first), ADR-0062 (software CPU rendering backend) and ADR-0063 (Linux text pipeline) are **Accepted — 13F-impl-1 scope only**, effective this commission, recorded piecewise exactly as the 13A–13D precedent. No carry-over beyond impl-1; acceptance of any later slice (impl-2 text port, impl-3 input, impl-4 closure/docs) requires its own commission.

The impl-1 slice authorized by this record is exactly:

1. New crate `runtime/nexa-desktop` (crate name per F7 — the design left `runtime/nexa-ui-desktop` vs `runtime/nexa-ui-linux` open; the owner picked **`nexa-desktop`**, matching the `nexa-ui-android` runtime-crate pattern; verify binary **`nexa-desktop-verify`**, `--verify` mode, no CLI surface change).
2. The software (CPU) framebuffer painter: integer `RGBA8` buffer, hand-written `fill_rect` / clip (push/pop) / v2 translation (push/pop) / permille opacity scopes; balanced-scope validation with fail-visible errors; **no GPU claim anywhere** (plan §5.13F non-goal).
3. X11 presentation via **`x11rb`** (PD-46 vendoring): window creation, `XPutImage` presentation path (X11 core; the safe-FFI-free path). **MIT-SHM is deferred**: the safe-Rust path to a writable shared mapping (e.g. `rustix::mm`) ends in raw-pointer dereferences that the workspace `unsafe_code = "forbid"` lint must reject; MIT-SHM therefore requires a future PD-3 disposition + cap decision, or a crate that wraps it safely. impl-1 ships **XPutImage only**; MIT-SHM is a documented follow-up, not a silent omission. (F13 observed: the fallback holds; proceed-and-document was the owner-ratified disposition.)
4. The verify harness: `nexa-desktop-verify --verify` builds the bundled end-to-end 9B/9C/9D/9F fixture (same composition as the Android verify app: title/button/two labels/TextField), renders it into a window, prints `NEXA_DESKTOP_OK nodes=… dl_cmds=…` (+ counts), exit 0. `--dump-framebuffer <path>` dumps the RGBA buffer + JSON metadata (FNV-1a + sha256) for CI evidence.
5. The framebuffer golden contract (PD-47) and the buffer-side determinism check (FNV-1a; cross-checked against the design session's scratch value `2af71b05503ffe25` for the identical paint recipe in `tools/verify/framebuffer_check.py`).
6. Unsupported-in-impl-1 commands (`DrawText`, `TextPlaceholder`, image/native-leaf placeholders, v2 balance failures) render the **labelled placeholder posture** (visible distinct paint + diagnostics counter) and never silently disappear (RND-INV-11). Text rasterization is NOT in impl-1 (PD-46 records why); the placeholder is the fail-closed stand-in until the impl-2 text port is commissioned.
7. CI job `13F desktop (headless X11 smoke)` per PD-47 (Nexa CI only; Xvfb; never `continue-on-error`).

**Explicitly not authorized by this record:** the 13F-impl-2 text port (blocked; see PD-46), 13F-impl-3 (input/keyboard/pointer/resize/focus dispatch — per design §12), 13F-impl-4 (docs/closure), any Wayland or winit path, any packaging, any GPU/EGL/Vulkan, any a11y/AT-SPI capability (F6 recorded as non-claim; see KNOWN_LIMITATIONS 13F-impl-1 addendum), any release/marketing/comparative claim.

**F-decisions recorded here (owner pre-approvals, 2026-12-31 commission text):** F1 (X11-first ratified) ✓; F2 (software backend ratified; `tiny-skia` rejected for v1) ✓; F3 (ADR-0063 ratified as design intent; the impl-1 slice implements none of it — see PD-46) ✓; F6 (a11y non-claim ratified — no AT-SPI/ATK; keyboard operability smoke-observed only; documentation obligations land at impl-4) ✓; F7 (crate name `runtime/nexa-desktop`) ✓; F8 (non-claim lines ratified: window decorations WM-owned; macOS/Windows `planned`-only; Wayland documented follow-up, never claimed otherwise) ✓; F9 (native posture ratified: no wasm in 13F; Rust staticlib into the native process; Backend-0 C11 for apps as usual) ✓; F10 (`tools/verify/framebuffer_check.py` proposed — adopted) ✓; F11/F8-golden (golden corpus interpretation: reuse `tests/web/fixtures/v2-transform-opacity.json` as a **read-only** engine-artifact scenario input for desktop painter tests; desktop framebuffer goldens are desktop-specific and committed under the desktop crate; `tests/web/fixtures/` untouched; the v11 Compact/Pro twin pair is NOT required for impl-1 — it pins web artifact serialization, not the desktop path) ✓; F13 (MIT-SHM unavailable ∧ XPutImage holds ⇒ proceed-and-document) ✓; F14 (shared Android↔desktop corpus: **deferred**, identical to D5/D6 handling in 13D) ✓.

**Baselines preserved:** frozen parser/sema/HIR untouched (zero diff vs `15229c38`); unsafe cap **106/38** unchanged (Δ0); PD-7 lockfile = workspace path deps only (PD-46); PD-25 in-tree SHA-1 scope untouched; PD-19 (thread-per-connection; reactor unused) untouched; PD-17 (kqueue blocked-resource; no claim) untouched; PD-14 (F-12D-04) untouched; PD-2 (safe-subset wording) preserved; PD-11 (freeze default) preserved; OQ-UI-20 / OQ-INV-01 (DEFERRED) untouched; 13C impl-3/impl-4 (DEFERRED, PD-31) untouched; 13E (PD-9 blocked-resource) untouched; 13H (deferred) untouched; tag `v0.1.0-rc.1` unmoved; PR #49 merge owner-only; recovery branch untouched.

## PD-46 — PD-7 sign-off: vendored X11/display stack for 13F (13F-impl-1) — swash 0.2.11 exception recorded

**Decision (owner-approved, 2026-12-31, 13F-impl-1 commission — pre-approval F4).** PD-7 sign-off is granted for the **vendored path-dependency** stack that 13F-impl-1 adds; `Cargo.lock` contains workspace path entries only; **no crates.io fetch occurs anywhere** (sandbox and CI). Pins and provenance (all fetched 2026-12-31 from GitHub/codeload at the named tags; `sha256sum` of each served tarball recorded below):

| Crate | Version | Upstream tag | sha256 of `codeload.github.com/<owner>/<repo>/tar.gz/refs/tags/<tag>` | License |
|---|---|---|---|---|
| `x11rb` | 0.14.0 | `v0.14.0` @ `psychon/x11rb` (e215c90b) | `f2213c5d19c7aae7c26cdcda713b55ff56bdb7bd2288dcbd4b6ff604d875cf05` | MIT OR Apache-2.0 |
| `x11rb-protocol` | 0.14.0 | (same tarball) | (same) | MIT OR Apache-2.0 |
| `rustix` | 1.0.8 | `v1.0.8` @ `bytecodealliance/rustix` | `e37252aae81ccf4da2934e89954ef414db1395732f0ae563e53302283e348ce5` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| `linux-raw-sys` | 0.9.4 | `v0.9.4` @ `sunfishcode/linux-raw-sys` | `1bce6ee20062984b775c9f289a992d76945643b5fa56f323e3750ae371466118` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| `libc` | 0.2.168 | `0.2.168` @ `rust-lang/libc` | `6b48fe3c9edc24db64545c32b02e28b3a17b1c799e3b0c70f046481bfbd28bd4` | MIT OR Apache-2.0 |
| `errno` | 0.3.10 | `v0.3.10` @ `lambda-fairy/rust-errno` | `9d65bd25e4e31062c494bd5e70ffd5158db55995759bfbd9f6554f560b1511cd` | MIT OR Apache-2.0 |
| `gethostname` | (in-tree shim, `1.0.0`) | n/a — see below | n/a | MIT OR Apache-2.0 |
| `bitflags` | 2.10.0 | reused `vendor/text-shaper/bitflags` | (see `vendor/text-shaper/README.md`) | MIT OR Apache-2.0 |

**Why this closure and not less.** `x11rb`'s mandatory graph forces `rustix` (unconditional, `default-features = false; features std,event,fs,net,system` — the blocking-`poll` path) and `gethostname` (unconditional); `rustix` forces `linux-raw-sys` (linux-raw backend, default) and `bitflags` (no default features); `linux-raw-sys` and the non-linux `libc` backend entries drag `libc` into the *resolution* graph on all platforms (lockfile is platform-independent); `errno` is required in the resolve graph (target-specific optional elsewhere). MIT-SHM presentation was **not** taken (PD-45 item 3). No `allow-unsafe-code`/`dl-libxcb` feature is used.

**Assembly-only patches applied (no behavioral/source changes):**
1. Registry→path wiring of every entry above (mirroring `vendor/text-shaper/README.md` patch 1); feature sets verbatim (x11rb default + `shm` per F4/design proposal; rustix `std,event,fs,net,system`).
2. `rustix`: `[dev-dependencies]` stripped (build-material rule); `[target.'cfg(windows)'.*]` sections removed (Linux-first v1; re-add from upstream for a port); both `libc`/`errno` target entries point at `../libc`/`../errno`.
3. `errno`: `cfg(windows)`/`cfg(wasi)`/`cfg(hermit)` dependency sections removed (same rule).
4. `libc` and `linux-raw-sys`: unmodified upstream sources (dev-dependencies of a non-member leaf are ignored by the resolver; `libc` keeps its own manifest verbatim; `linux-raw-sys` unchanged).
5. **`gethostname` was NOT fetchable anywhere reachable**: upstream `swsnr/gethostname.rs` lives on Codeberg — TLS EOF (same egress class as `deb.debian.org`); crates.io unreachable (TLS EOF); GitHub search confirms no canonical mirror with the needed tags. Per the vendoring convention (and to keep this build honest), **`vendor/gethostname` is an in-tree Linux compatibility shim** implementing exactly the one function x11rb calls (`gethostname::gethostname() -> OsString`) by reading `/proc/sys/kernel/hostname` (trimmed; `"localhost"` fallback). It contains zero `unsafe`, zero I/O beyond one read, and no network. **Revisit:** if the owner later permits a networked build or a reachable mirror of the true crate, replace the shim with byte-identical upstream + record sha256; the shim is a documented deviation, not silence.
6. `bitflags` is the existing vendored 2.10.0 — no second copy.

**Verification at pin (1.100.1 PyPI wheels, offline, `CARGO_NET_OFFLINE=true`):** `cargo check` of a probe crate depending on vendored x11rb (`shm` feature) completes; the vendored tree parses and resolves with zero crates.io access; `x11rb::connect` executes and fails identically with/without `$DISPLAY` (expected). MSRV 1.97 evidence delegates to CI MSRV (1.97.0 PyPI wheel unavailable — same as 13D). License table: all permissive; no copyleft; Unicode-3.0 unaffected (not in this set). No build script invokes a C compiler; no C/C++ sources are built.

**swash 0.2.11 — UNSOLVABLE HERE, recorded as the impl-2 blocker (NOT a silent substitution).** ADR-0063 proposes swash 0.2.11 (2026-12-14). Availability, checked 2026-12-31: (i) `dfrg/swash` GitHub tags stop at `v0.2.6` (ls-remote; **no v0.2.7…v0.2.11 tags exist upstream**); (ii) `static.crates.io`, `index.crates.io`, `crates.io/api` all fail with TLS EOF (egress allowlist); (iii) Codeberg unreachable. The newest fetchable swash source is **v0.2.6** (sha256 of tarball `e29192ed5c84c73a6d8b593b9cc5ec63e4e86d3f1cf222e8ee4deec291fd9e97`). **No non-vendored swash of any version is added silently.** Per F4's swash fallback clause: text rasterization is **excluded from 13F-impl-1** (which per design §12 carries no text anyway; design §12 places the text port at impl-2). **Owner decision required for impl-2** (next commission): (a) accept `swash v0.2.6` as the pin (recorded delta vs 0.2.11: verify the 0.2.7…0.2.11 deltas on next networked build; swash is not in the shaped-text path, only glyph coverage), (b) hold impl-2 for a crates.io-capable build environment, (c) authorize the zero-dep placeholder-text posture (ADR-0062 Alternative F). impl-1 proceeds without swash and without text.

**Bookkeeping.** `Cargo.lock` gains workspace **path** entries only (zero `source =` lines beyond the existing ones); `[workspace] exclude` gains `vendor/x11rb`, `vendor/x11rb-protocol`, `vendor/rustix`, `vendor/linux-raw-sys`, `vendor/libc`, `vendor/errno`, `vendor/gethostname`; `[workspace.dependencies]` gains path entries with their commented provenance; scanner (`tools/security/unsafe_inventory.py`) unmodified; cap **106/38** unchanged — the vendored tree is not workspace members (shaper precedent) and is outside the cap's scope, as ADR-0028 recorded for the shaper.

**Non-effects.** No frozen parser/sema/HIR edits. No new unsafe operations (Δ0; our crate adds none). PD-2/11/14/25 preserved. OQ-INV-01 unaffected. Tag unmoved; PR #49 owner-only.

## PD-47 — CI policy for the 13F desktop smoke: Xvfb display-less job, Nexa CI only, never continue-on-error (13F-impl-1)

**Decision (owner-approved, 2026-12-31, 13F-impl-1 commission — pre-approval F5/F10).** The new CI job in `.github/workflows/ci.yml`:

- **Name:** `13F desktop (headless X11 smoke) — xvfb-run`.
- **Placement:** **Nexa CI (`ci.yml`) only** (design proposal accepted); Release Gates unchanged; no existing job weakened, renamed, or removed (MSRV 1.97.0, OQ-1 1.100.1, Android 9G, 13D web legs, recording-shim, Docs/Links — all untouched).
- **Legs (additive):**
  1. `cargo test --locked -p nexa-desktop` (workspace gate, both baselines implicitly) — runs the buffer-side determinism test (FNV-1a vs committed constant) and the structural/fail-closed unit tests (Leg-A equivalent). No X server needed.
  2. Buffer golden check (no X required): `cargo run --locked -p nexa-desktop --bin nexa-desktop-verify -- --dump-framebuffer /tmp/nexa-frame.rgba` then `python3 tools/verify/framebuffer_check.py /tmp/nexa-frame.rgba` — recomputes FNV-1a (and sha256) and compares with the committed golden (`runtime/nexa-desktop/tests/framebuffer_golden.v1.json`).
  3. Window leg (CI-authoritative): `xvfb-run -a cargo run --locked -p nexa-desktop --bin nexa-desktop-verify` under headless Xvfb — creates the window, paints the scenario, presents, asserts `NEXA_DESKTOP_OK` on stdout, then dumps the framebuffer and re-checks the golden. **Never `continue-on-error`; any failure fails the job** (PD-38 pattern). Runner-image evidence that Xvfb is present on `ubuntu-latest`: `actions/runner-images` release notes list `xvfb 2:21.1.12-1ubuntu1.8/.9` (Ubuntu 24.04 image lists) and `xvfb 2:21.1.22-1ubuntu1.2` (Ubuntu 26.04 / `ubuntu26` lists) — see Phase 13F design report §4; **observed at this job's head only after the first run**.
- **Evidence artifact:** `desktop-smoke-evidence/` (framebuffer dump + `desktop-marker.log` + `framebuffer_check` output) uploaded always (failure diagnosis), mirroring `nexa-verify-evidence-*`.
- **Failure posture:** if Xvfb cannot provision or the window leg fails, this report records the exact error/annotation and the 13F display gate is **UNMET** (PASSED_WITH_DOCUMENTED_LIMITATIONS) — never a silent green, never a weakened fence (owner F5; PD-38).
- **Golden contract:** the golden pins *this* host/toolchain/renderer bytes only; it is not a pixel-parity instrument, not a cross-distro claim, not a text-rasterization claim, and never evidence of a11y or performance behavior. Regeneration is an explicit reviewed act (`--write-golden`-style change, own commit, documented in the impl report).
- **F10 tool:** `tools/verify/framebuffer_check.py` (Python stdlib only — `hashlib`/`json`/`sys`), takes a dump path (or `-` for stdin), recompute, compare, exit 0/1 with `::error` lines on mismatch (android-pixel-evidence.py annotation pattern). Not committed as product code; it's a verifier, like `tools/verify/android-pixel-evidence.py`.

**Non-effects.** No gate removed; no workflow other than `ci.yml` touched; Android 9G and 13D legs unchanged; `UNSAFE_INVENTORY`/`unsafe_inventory.py` unmodified; unsafe cap **106/38** (Δ0); PD-7 lockfile = path entries only (PD-46); tag unmoved; PR #49 open; recovery branch untouched.

## PD-46 — Amendment (2026-12-31, 13F-impl-2 commission — swash 0.2.11 IS obtainable; strict GitHub provenance; option (a) accepted)

**Decision (owner-approved, 2026-12-31, 13F-impl-2 session brief — option (a), strict provenance).** The original PD-46 blocker text above is superseded in its availability conclusion, not in its provenance posture: **`swash 0.2.11` was fetched on 2026-12-31 as a pinned snapshot of upstream `dfrg/swash` branch `main` at commit `4c467b703f42968ff7a5297c288a5fcba7a95e37`** (there are still **no** tags beyond `v0.2.6` upstream; crates.io, `static.crates.io`, `index.crates.io` remain TLS-EOF/unreachable; Codeberg remains unreachable; `github.com`/`codeload.github.com`/`api.github.com` are reachable). The owner rejected (b) hold-for-crates.io and (c) zero-dep placeholder, and rejected (d) regressing the pin to v0.2.6 (does not clean provenance: zeno/yazi are untagged there too; moves backward from the design intent). **The design §5/ADR-0063 rasterizer choice is unchanged: swash 0.2.11.** This amendment records the source substitution (crates.io/Codeberg → GitHub codeload at pinned commit/tag) and the strict provenance the owner mandated.

**Provenance rules (owner-mandated, binding for every crate in this set).** For each vendored crate, `vendor/DESKTOP_TEXT.md` records: source URL (exact), commit SHA **or** tag (no floating branch reference — a branch name alone is never sufficient; snapshots pin the full commit SHA, which is immutable), download date, sha256 of the downloaded tarball, sha256 of the vendored tree (post-extraction, post-wiring; method recorded there), and SPDX license. No crate in this set is fetched from crates.io, Codeberg, or any registry.

**Reachability matrix (all fetched 2026-12-31 from `codeload.github.com`):** `dfrg/swash` @ `4c467b703f42968ff7a5297c288a5fcba7a95e37` ✓ · `dfrg/zeno` @ `334a74a79a7ea67f5cf4bbda6479e199f21b08b6` ✓ · `dfrg/yazi` @ `e5af2b6218ad549fdf0ba9d780075c671dea01bb` ✓ · `googlefonts/fontations` tag `skrifa-v0.50.0` (annotated tag object `61bfd7b0` → commit `73fab6938e44c6bd9f3afe2f4eda1cd66a603eec`) ✓ · `unicode-org/icu4x` @ `6628de5c83dedb5251493d4699743412700073e3` ✓ · `mystor/synstructure` @ `30cfafe36e42405e717a8e55da042a2835a698d7` (no tags upstream; `main` == `version_0.14` branch at 0.14.0) ✓ · `dtolnay/proc-macro2` tag `1.0.113` ✓ · `dtolnay/quote` tag `1.0.47` ✓ · `dtolnay/syn` tag `3.0.14` ✓ · `dtolnay/syn` tag `2.0.119` ✓ · `orlp/foldhash` tag `v0.2.0` ✓ · `matklad/once_cell` tag `v1.21.4` ✓ · `Storyyeller/stable_deref_trait` tag `1.2.0` ✓ · `Lokathor/bytemuck` tag `v1.23.2` (same tarball as the 9E record; sha256 `b7304333667ebc62dc294f33cc0c7b6fc48735adf1d43bcf7b512ae6442afefd` — matches) ✓. Note: codeload gzip output is **not byte-stable across time** (a 2026-12-31 re-download of the swash snapshot hashed `68c5c3d4…`, vs `8498e70b…` recorded earlier the same day; the commit is identical). Identity is therefore pinned by **commit SHA + extracted-tree digest**; tarball sha256 is recorded with its download date and is informational. crates.io/Codeberg: still unreachable, used nowhere.

**Closure inventory — correction of the estimate.** The 13F-impl-2 commission estimated "≈12 closure crates"; the implementation-time closure computed at `cargo metadata` resolution is **19 path entries**: `swash 0.2.11`, `zeno 0.3.3`, `yazi 0.2.2` (swash's `scale`+`render` default features), `skrifa 0.50.0`, `read-fonts 0.47.0`, `font-types 0.12.7` (swash's mandatory skrifa line, `>= 0.31.1, <= 0.50`), `yoke 0.8.4`, `yoke-derive 0.8.4`, `zerofrom 0.1.8`, `zerofrom-derive 0.1.8` (fontations `yoke` with `derive`), `stable_deref_trait 1.2.0` (yoke core dep, tag), `synstructure 0.14.0` (both derive crates), `proc-macro2 1.0.113`, `quote 1.0.47`, `syn 3.0.14` (icu4x line, `fold`/`visit`), **`syn 2.0.119`** (required additionally by `bytemuck_derive`, whose floor is `syn 2.0.1` — recorded explicitly; not interchangeable with the syn 3 line), `foldhash 0.2.0` (read-fonts `std`), `once_cell 1.21.4`, and `bytemuck_derive 1.10.1` (font-types' `bytemuck` feature = `derive` + `min_const_generics`). Consumed from the pre-existing vendored trees unchanged: `smallvec 1.13.2`, `bytemuck 1.23.2`, `core_maths 0.1.1`, `libm 0.2.11`, `unicode-ident 1.0.12`, `tinyvec` (unused here). **No crates.io dependency exists anywhere; `Cargo.lock` gains additive workspace path entries only; PD-7 intact.**

**Assembly-only completion (no behavioral/source changes).** The 9E vendor omitted the `derive/` member of the `Lokathor/bytemuck` v1.23.2 tree; this amendment vendors it verbatim at `vendor/text-shaper/bytemuck/derive/` (`bytemuck_derive 1.10.1`; same upstream tarball, same sha256 above) to satisfy `font-types`' `bytemuck/derive` feature. No file of the bytemuck tree is altered; the member is added exactly as upstream ships it. Registry→path wiring applied to all other crates in this set exactly as in `vendor/DESKTOP_X11.md` (patch 1 pattern; path deps point at the vendored locations; feature sets verbatim; `cfg(windows)`/wasi/hermit dependency sections dropped; `[dev-dependencies]`, `[[bench]]`, fuzz/codegen/dev tooling, and nested workspaces dropped as build material; workspace-inherited manifest keys (`license.workspace`, `repository.workspace`, `authors.workspace`, `include.workspace`, `rust-version.workspace`, `edition.workspace`) resolved to the upstream workspace's concrete values — icu4x root license Unicode-3.0, fontations root license MIT OR Apache-2.0, both repositories recorded in `vendor/DESKTOP_TEXT.md`; `[lints] workspace = true` stripped). `serde`/`serde_derive`/`serde_json` optional entries in font-types/read-fonts are **not vendored** (same rule as rustix's `windows-sys`: optional and unused on the Linux path; the features that reference them are dropped from the vendored manifests and are not enabled). No build script invokes a C compiler; no C/C++ is built.

**Licensing additions (owner-accepted 2026-12-31):** Unicode-3.0 for the icu4x-line crates (`yoke`, `yoke-derive`, `zerofrom`, `zerofrom-derive`); Zlib for `foldhash 0.2.0` (in the same Zlib/Apache-2.0/MIT family already present via `bytemuck`); everything else MIT OR Apache-2.0 except `stable_deref_trait` (MIT/Apache-2.0) and `synstructure` (MIT). No copyleft is introduced anywhere in the closure.

**Vendored-dep unsafe-counting precedent — confirmed, not assumed.** `tools/security/unsafe_inventory.py` scans `SOURCE_ROOTS = ("compiler", "runtime", "backend", "tools")` only; `vendor/` is excluded from the audit and carried by `deny.toml`/license posture instead (ADR-0028 shaper precedent; 13D/13F-impl-1 identical). The text closure is therefore **not counted toward the 106/39 cap**; the cap is unchanged (Δ0); `runtime/nexa-desktop` keeps `#![forbid(unsafe_code)]`. Scanner byte-identical.

**Revisit criterion (owner-mandated).** If a crates.io-capable environment exists later, verify the pinned swash snapshot commit against the crates.io-published `swash 0.2.11` (byte-identical unpacked tree expected modulo gzip and line-ending normalization) or record the divergence in this register; the same check applies to `zeno 0.3.3` and `yazi 0.2.2`. Until then the GitHub pin stands.

**Bookkeeping (executed with the impl-2 slice commit, additive only).** `[workspace] exclude` gains the text-closure directories; `[workspace.dependencies]` gains commented path entries; `Cargo.lock` gains additive path entries only (zero `source =` lines added beyond the existing set); CI widening for the text scenario per design §10/PD-47 lands in the impl commit; `unsafe_inventory.py` unmodified.

**Non-effects.** No frozen parser/sema/HIR edits. No unsafe operations added anywhere (Δ0). PD-2/11/14/25 preserved; PD-19/17/31/9 untouched; OQ-UI-20 / OQ-INV-01 / OQ-TXT-03 untouched; tag `v0.1.0-rc.1` unmoved; PR #49 owner-only; recovery branch untouched; no release/marketing/comparative claim.

## PD-48 — PD-5 revisit: alternate native backend in design scope; 13G-design commissioned; PD-5 Phase-12 text unchanged (2026-12-31)

**Revisit recorded (owner decision, 2026-12-31, PHASE 13 — 13G-design commission).** PD-5 (12B: "llvm/Cranelift are post-RC; 13G requires its own ADR and PD-5 revisit before any backend work") is **revisited** as follows, additively, without altering PD-5's text:

1. **13G is design-authorized only.** A design-first track — alternate native backend (`Backend-1`: Cranelift or LLVM) — is in scope for Phase 13 as of 2026-12-31. Output of the commission is feasibility evidence + design + **Proposed** ADRs (ADR-0064/0065/0066/0067) + an owner-decision list. **No implementation is authorized; no ADR becomes Accepted by this PD; PD-7 sign-offs for the proposed dependency closure are explicitly deferred to the next commission (ADR-0065 proposal table); Backend-0 (C11) remains the default and the RC backend; the `--backend=` flag, if it ever ships, ships opt-in.**
2. **PD-5's "no LLVM in Phase 12" remains historical and in force** for Phase 12 exactly as written. Nothing in this PD authorizes LLVM (or Cranelift) in Phase 12, moves the RC, or rewrites the Phase-12 plan.
3. **PD-7 is preserved.** Zero external crates.io dependencies are added by this PD; `Cargo.lock` is untouched by it (the proposed closure in ADR-0065 is GitHub-codeload-pinned path vendoring per the PD-46 recipe and lands only after explicit owner sign-off). The two `deny.toml` allow-list additions proposed in ADR-0065 (`Apache-2.0 WITH LLVM-exception`, `Unlicense`) are gate changes requiring their own owner sign-off and are **not** effected by this PD.
4. **Frozen stages unchanged** (parser/sema/HIR/MIR; expected NONE of 13G edits them — the backend is a codegen-layer consumer). Unsafe cap unchanged (106/39; vendor not counted; Backend-1 crate proposed `#![forbid(unsafe_code)]`; Δ0 expected).
5. **PD-2 / PD-11 / PD-14 / PD-19 / PD-17 / PD-25 / PD-9 / PD-31 preserved.** PD-9 (iOS), PD-31 (13C impl-3/4), PD-17 (kqueue design-only), PD-19 (thread-per-connection default) untouched. No OQ is resolved by this PD. Tag `v0.1.0-rc.1` unmoved; PR #49 owner-only; recovery branch untouched.
6. **Next gate:** owner response to the 13G-design owner-decision list (G1–G12 in the report/design doc). Until then 13G-impl-1 is **not commissioned** and this PD starts nothing in code.

## PD-49 — 13G-impl-1 ratification: ADR-0064/0065/0066/0067 accepted for 13G-impl-1 scope only; G1–G12 resolved; PD-7 sign-off for the ADR-0065 closure + two deny.toml additions (2026-12-31)

**Decision (owner-approved, 2026-12-31, PHASE 13 — 13G-impl-1 commission — owner pre-approvals §1–7 of the commission text).** ADR-0064, ADR-0065, ADR-0066 and ADR-0067 are **Accepted — 13G-impl-1 scope only**, piecewise exactly as the 13A–13F precedent; **no carryover beyond impl-1** (impl-2+ require their own commissions and their own PD). Frozen allowlists of all four ADRs verified as **NONE**; each ADR's scope verified within PD-7/PD-25/unsafe cap; no overreach found ⇒ no STOP.

**G1–G12 resolutions (owner pre-approvals applied 2026-12-31):**

- **G1 — ADR-0064 ratified: Cranelift-first.** LLVM remains a documented, separately-gated follow-up; **not commissioned** (no probe job, no inkwell, no apt leg). PD-5 revisit record = PD-48 (see **G11**); PD-5's Phase-12 text unchanged.
- **G2 — Backend choice: `--backend=cranelift`**; opt-in; **Backend-0 (C11) remains the default and the RC backend**; `--backend=llvm` not implemented; no config-file default; thread-per-connection default (PD-19) preserved.
- **G3 — Trap mapping: explicit abort-symbol calls** (the same runtime abort symbol Backend-0 uses; never a bare Cranelift `trap`). Differential runner compares `(exit, stdout)` only. The bare-trap+normalized-exit-code alternative is NOT chosen.
- **G4 — Differential execution: AOT+subprocess** (`cranelift-object` + system `cc` + subprocess) — the design default, **Δ0**: no in-process JIT transmute site is commissioned; if ever commissioned it requires its own owner gate (impl-3) and a cap-ratification PD (106/39 → 107/40, PD-40/44 pattern). No JIT invocation exists in impl-1.
- **G5 — PD-7 sign-off GRANTED, exact scope.** The ADR-0065 tabled closure — **17 internal path-vendored crates** from `bytecodealliance/wasmtime` tag `v51.0.0` (cranelift-codegen/-codegen-meta/-codegen-shared/-srcgen/-isle/-assembler-x64(+meta)/-entity/-bitset/-bforest/-control [`default-features = false`]/-frontend/-module/-jit/-native/-object; interpreter/reader NOT vendored; 4 are build-time-only) + **20 external pinned path entries** (`regalloc2 v0.15.2`; `allocator-api2 v0.2.21` (apache-2.0 manifest, `--cap-lints=warn` per G6); `target-lexicon v0.13.5`; `bumpalo v3.20.2`; `hashbrown v0.17.0` **and** `v0.16.0`; `rustc-hash v2.1.1`; `log 0.4.28`; `smallvec v1.15.1`; `libm` commit `dfd2203a4d6110820ad7bb65cafe1bf331a03a3d` (compiler-builtins `libm/` subtree, tag `libm-v0.2.16`); `gimli 0.33.0`; `fnv v1.0.7`; `indexmap 2.15.0`; `equivalent v1.0.3`; `object v0.40.0`; `memchr 2.7.6`; `crc32fast v1.5.6`; `cfg-if v1.0.5`; `anyhow 1.0.105`; `libc 0.2.190`; `memmap2 v0.9.11` (RazrFalcon/memmap2-rs substitute-home pin — provenance caveat accepted as recorded); `region v3.0.2`; `bitflags 1.3.2`; `serde v1.0.228` (+serde_core/serde_derive, offline-resolution only); plus reuse of in-tree `proc-macro2 1.0.113` / `quote 1.0.47` / `syn-2 2.0.119` / `unicode-ident 1.0.12` / `stable_deref_trait 1.2.0` / `foldhash 0.2.0`) — **37 path entries total**, `Cargo.lock` gains additive workspace path entries only, **zero `source =` lines (PD-7 intact)**. **The two `deny.toml` allow-list additions are authorized as gate changes in the impl-1 commit: `Apache-2.0 WITH LLVM-exception` and `Unlicense` (memchr's `Unlicense OR MIT`).** heck 0.5.0 (build-time only) is commit-pinned `070693322aee7c5c7fbee7c9964bf8d7d3a29c96`. No crate beyond this list is authorized — any addition needs a new PD-7 sign-off.
- **G6 — `--cap-lints=warn` policy:** `.cargo/config.toml` (assembly-only); vendored manifests keep upstream bytes verbatim (the `[lints]` assembly alternative is declined). No source edits anywhere in vendor/.
- **G7 — CI policy: ONE new job, Nexa CI (`ci.yml`) only:** `13G cranelift build+differential` on `ubuntu-latest`; never `continue-on-error`; starts **BLOCKED-resource until observed green once** (PD-38/PD-47 posture); cargo-deny leg re-evaluates with the two new allows. **ASan JIT job NOT commissioned** (G4 = default). All existing jobs untouched (MSRV 1.97.0, OQ-1 1.100.1, Release Gates, Android 9G, 13D web legs, 13F desktop/xvfb-run, recording-shim, Docs/Links, Feature-enabled 13B, 13D wasm32, OQ-1/3).
- **G8 — Differential harness location: `compiler/nexa-codegen-cranelift/tests/`** (not `tools/verify/`).
- **G9 — `CodegenOutput` telemetry: NO additive field.** `CodegenOutput` (and `nexa-codegen`) unchanged; the harness measures externally. The proposed `codegen_native_ms: Option<f64>` is not authorized.
- **G10 — Plan exit-gate path: `docs/compiler/BACKENDS.md`** (no `docs/spec/` tree); the gate itself lands at impl-3; any plan-text amendment lands with it.
- **G11 — PD-48 acknowledged** as the canonical PD-5-revisit record.
- **G12 — Cross-arch differential scope: Linux x86-64 only.** aarch64 remains designed-in/uncommissioned; every other known-target row fails closed with an explicit diagnostic (never a silent wrong-arch artifact).

**Explicitly NOT authorized by this record:** no Backend-0 default switch; `--backend=llvm`; any LLVM probe/apt job; `opt_level=speed` (impl-3+, own gate); Backend-1 `--debug-map`/DWARF slice (separate commission); `docs/compiler/BACKENDS.md` (impl-3); 13G-impl-2/impl-3/impl-4 scope; any new crate beyond `compiler/nexa-codegen-cranelift`; any crate beyond the G5 closure; any change to frozen parser/sema/HIR/MIR; any unsafe in our crates (new crate = `#![forbid(unsafe_code)]`; vendored unsafe not capped per PD-46 precedent — cap stays **106/39, Δ0**); any performance/comparative/marketing claim; closing Phase 13.

**Preserved:** PD-2/11/14/19/17/25/9/31/38/46/47/48; PD-19 thread-per-connection default; unsafe cap **106/39 (Δ0)**; frozen stages untouched (verified: zero diff vs `15229c38`); golden fixture `c23f0e9c79cdf1ee` untouched; X-29 OPEN/BLOCKED; E0603; OQ-UI-20 + OQ-INV-01 DEFERRED; 13C impl-3/4 DEFERRED (PD-31); 13E blocked (PD-9); 13H deferred; 13D/13F closed; PR #49 open (owner-only); recovery branch untouched; tag `v0.1.0-rc.1` unmoved; no release/marketing/comparative claim.
