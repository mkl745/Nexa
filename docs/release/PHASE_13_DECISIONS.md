# Phase 13 Owner Decisions (PD-15 … PD-24)

> Recorded 2026-12-28 at the start of the **13B-impl-1** commission
> (`arena/7debe82d-nexa`, HEAD `a6f2767` at record time). These are
> **post-plan** decisions (plan §5.13B does not number them). Phase 12's
> PD-1…PD-14 remain canonical in `docs/release/PHASE_12_DECISIONS.md` and
> are unchanged. Companion design: `docs/architecture/PHASE_13_13B_DESIGN.md`;
> ADR: `docs/decisions/ADR-0053-async-reactor-tls-websocket.md` (Proposed →
> Accepted for 13B-impl-1 scope only, per that session's commission).
>
> Authority: release owner, 13B-impl-1 session brief, 2026-12-28 (PD-15…PD-19); 13B-impl-2 session brief, 2026-12-28 (PD-20); 13B-impl-3 session brief, 2026-12-28 (PD-21…PD-24).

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
