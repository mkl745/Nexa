# Phase 13B Design Report — Async reactor + TLS termination + WebSocket (supersede ADR-0018/0019)

- **Date:** 2026-12-28
- **Branch:** `arena/7debe82d-nexa` (HEAD at session start: `7852482`)
- **PR:** #49 (open; **never merged by this session**; merge = owner)
- **Status:** **COMPLETE (design only). No implementation performed or authorized.** ADR-0053 is **Proposed**. 13B-impl-1 must not start until the owner commissions it (and ADR-0053 is accepted at that time per precedent).
- **Commission:** 13B-design (brief 2026-12-28). Plan-normative: `docs/architecture/PHASE_13_PLAN.md` §5.13B.
- **Scope authority:** §5.13B only. Frozen parser/sema/HIR: **zero touches** (all work is runtime/C-layer + docs).

---

## 0. Pre-conditions and drift recovery (incident #2)

At session start, HEAD was found at **`15229c3` (main)** with a massively dirty
tree — a recurrence of the external `.git` rollback class observed earlier the
same day. Recovery (all steps recorded; no history rewritten; recovery branch
untouched):

1. `git fetch origin arena/7debe82d-nexa` → `7852482`.
2. Backup of the dirty tree: `/tmp/nexa-13b-backup/drift.patch` (346,688 B),
   `vs-origin.patch` (1,230,241 B), `vs-origin-files.txt` (86 files),
   `worktree.tar` (21 MB). `/tmp` is volatile — these backups are not durable.
3. Content-equality check: all **86** files differing from origin were
   verified byte-identical via `cmp` against `git show origin:<path>`
   (zero CONTENT-DIFFERS; the earlier `md5sum` mismatch on
   `check_workflow_pinning.py` was a hash-basis difference, proven equal by
   `cmp`).
4. `git reset --hard origin/arena/7debe82d-nexa` → clean `7852482`.
   No force-push; no rewritten history; `recovery/13c-animations-096042d-drifted`
   untouched and unpushed.

## 1. Baseline (pre-design, clean `7852482`)

| Item | Result |
|---|---|
| Rust 1.100.1 (`--workspace`, doctests included; bfd recipe; `--locked --offline -j 2`; `CARGO_TARGET_DIR=/tmp/target-1100-13b`) | **GREEN — 166 test-result lines / 1350 passed / 0 failed** (`CARGO_EXIT=0`; log: `/tmp/13b-baseline-1100.log`) |
| vs `reports/PHASE_13_13C_ANIMATIONS_REPORT.md` final counts (166 / 1350 / 0) | **Match — no delta, no stop condition** |
| Rust 1.97.0 | **Not locally provisionable** (PyPI publishes `rustc-bin` ≥ 1.100.0 only; `pip3 index versions rustc-bin` shows 1.100.0/1.100.1/1.101.0). Per owner decision #2, **CI `msrv-floor-1-97` is the authoritative 1.97.0 evidence** — green at `7852482` (2m27s, run recorded in the 13C report). No local 1.97.0 claim is made. |
| Doctest path | Doctest-capable via `RUSTDOCFLAGS` with bfd flags (as re-established in 13C); included in the 166 lines (36 doctest suites, as before) |
| fmt (rustfmt) | CI gate is authoritative; pre-formatting applied to minimize annotation rounds (13C needed 4) — this session adds no Rust code, so no fmt exposure |

## 2. Scope followed (plan §5.13B, item by item)

| Plan item | This session |
|---|---|
| (1) Supersede ADR-0019 blocking-I/O-only policy via new ADR: async reactor for Linux (epoll) + macOS (kqueue), narrow unsafe carve-out, raw `extern "C"`, no `libc` without PD-7 authorization | **ADR-0053 drafted (Proposed)**. Reactor design: new audited crate `runtime/nexa-reactor` (≤ 12 sites cap, enumerated in ADR/design §3). kqueue = design-only, **unverified (no macOS; U-1)** |
| (2) TLS termination in the HTTP server (system OpenSSL boundary as today; SNI/hostname verify on; no cert pathing beyond explicit config; min TLS 1.2, no fallback) | **Designed** (design §4): `nexa-http` gains `with_tls` behind the existing `tls` feature; `TlsAcceptor` on blocking workers; fail-closed startup; no ALPN/tickets/resumption; plan-normative choice kept |
| (3) WebSocket (RFC 6455) minimal server: handshake, text/binary frames, ping/pong, close — opt-in, negotiated upgrade, 403 on non-upgrade paths, no subprotocol auto-negotiation | **Designed** (design §5): strict handshake (101/400/403), masked-frame enforcement, close semantics, static subprotocol allow-list only, no extensions |
| (4) Keep thread-per-connection fallback, selectable by config; reactor not a forced replacement | **Designed** (design §7): `TransportKind::{Blocking(default), Reactor(opt-in)}`; default unchanged (PD-11); parity suite + soak gate defined |
| (5) H-4 incremental-granularity finding → ADR-0010 scope discussion (note only) | **Recorded** (design §6): orthogonality note; no ADR-0010 rewrite performed or authorized |

**Not done / not authorized (by design of this commission):** no
implementation; no ADR-0053 acceptance; no edit of ADR-0018/0019 status lines
(supersession recorded at acceptance/impl time); no `unsafe_baseline.json`
change; no `UNSAFE_INVENTORY.md` regeneration (baseline unchanged — inventory
md untouched); **`SECURITY_REVIEW.md` not edited** (boundary-table update is a
13B-impl exit gate, not a design-time edit); no frozen-crate edit; no OQ
resolution; RC tag `9d9814b` untouched; PR #49 unmerged.

## 3. ADR-0053 (Proposed) — what it records

Path: `docs/decisions/ADR-0053-async-reactor-tls-websocket.md` (also added to
`docs/decisions/README.md` index; note: the index stops at ADR-0046 for
0047–0052 — 0053 appended, pre-existing gap not backfilled here).

1. **Supersession scope:** ADR-0019 superseded in full for the I/O model
   (task-level-only → opt-in readiness reactor + mandatory blocking
   fallback); ADR-0018 superseded **§1 only** (server model); ADR-0018 §2
   measurement methodology and ADR-0011's language async contract unchanged;
   PD-2/PD-11 wording preserved.
2. **Exact proposed new unsafe sites** (enumerated **before** the carve-out is
   granted — owner decision #4): Linux `sys_linux.rs` ≤ 9 sites (one
   `extern "C"` block + 7 `unsafe {}` wrappers + ≤ 2 `unsafe impl Send` —
   `Sync` deliberately not granted); macOS `sys_macos.rs` ≤ 3 sites (extern
   block + wrappers) **unverified**; total cap **≤ 12 sites / +1 crate
   (36 → 37 crates; 87 → ≤ 99 sites)**. All `bounded`/`justified` with the
   `nexa-tls` reviewer-note style; **zero `unbounded`** or the carve-out does
   not land. No blanket lift of the 3-crate policy. If the cap is exceeded at
   impl time: hard stop → ADR re-open or BLOCKED.
3. **PD-7:** no new `crates.io` deps; `nexa-reactor` = zero deps beyond std +
   workspace. Alternative route explicitly recorded: owner may authorize the
   `libc` crate (replaces raw externs) — one PD-7 decision, recorded in the
   ADR. Vendored pure-Rust TLS (rustls + ring) is **recorded as a proposal
   only** and is **not** adopted (plan-normative = system OpenSSL); adopting
   it requires owner sign-off **before 13B-impl-3** and a redesign of the TLS
   step.
4. **F-12D-03:** new crate carries an explicit reviewed lint status in the
   inventory (planned `allow` + ADR-0053 pointer); the 16 pre-existing
   unlint-gated crates remain Deferred (out of scope).
5. **Open questions surfaced for owner (before impl):** (1) `libc` vs raw
   `extern "C"`; (2) TLS stack (system OpenSSL vs vendored rustls — sign-off
   before 13B-impl-3 if changed); (3) TLS-on-reactor deferred; (4) kqueue
   verification budget (macOS runner) vs Linux-only closure with recorded
   `BLOCKED-resource`; (5) default-flip economics after parity evidence.
6. **Rejected alternatives** (epoll level-triggered only — no `EPOLLET`; no
   tokio/mio/async-std; no TLS-on-reactor; no permessage-deflate; no
   subprotocol auto-negotiation; thread-per-connection **not** removed).

## 4. Reactor design (summary — full detail in `PHASE_13_13B_DESIGN.md` §3)

- New crate `runtime/nexa-reactor`: **readiness only**; no I/O on user
  buffers; safe public API (`Reactor`, `InterestId { slot, generation }`,
  level-triggered `EPOLLIN|EPOLLOUT|EPOLLRDHUP`; kqueue behind the same trait
  for macOS, design-only).
- Generation-checked interests (ADR-0020 pattern); drop-deregisters;
  stale tokens fail closed.
- `nexa-async` integration is **additive**: reactor is a readiness driver
  beside the untouched timer/`Clock` driver; one reactor thread per `Server`
  (`nexa-http-reactor`); workers execute connection tasks exactly as today in
  blocking mode; bounded connection queue reused **unchanged**; all existing
  `tests/reliability.rs` apply to both transports.
- `nexa-async` cannot carry unsafe ⇒ the reactor cannot live there.

## 5. TLS design (summary — design §4)

TLS terminates **in `nexa-http` on blocking workers**, never on the reactor
path in 13B. `ServerBuilder::with_tls(TlsServerConfig { cert_chain,
private_key, min_version: Tls12 (fatal-fail floor, unlowerable), client_auth:
Option<PathBuf> })` — explicit paths only, no default discovery, loaded once
at build, restart to reload. No ALPN (HTTP/1.1 only), no resumption tickets,
no keylog. Missing OpenSSL → `TlsError::Unavailable` → **fail-closed startup**,
never plaintext fallback. SNI honored only for logging/static config. Note:
the `tls` feature in `nexa-http/Cargo.toml` exists but **no code references
nexa-tls yet** — 13B-impl-3 is what makes it real.

## 6. WebSocket design (summary — design §5)

Opt-in per route; strict handshake (GET, `Upgrade: websocket`,
`Connection: Upgrade`, `Sec-WebSocket-Key` base64/16 bytes,
`Sec-WebSocket-Version: 13`; 400 on any violation; **403 on non-upgrade
requests to WS routes**; Origin allow-list fail-closed; subprotocol
allow-list static-only, header omitted on no match, `400` only when the
route declares `require_protocol`). Frame codec: text/binary/continuation/
close/ping/pong; client frames MUST be masked (`1002`); control ≤ 125 B,
never fragmented; RSV must be zero; caps (`max_message_bytes` 1 MiB /
`max_frame_bytes` 256 KiB) → `1009`; text UTF-8 validated → `1007`; close
echo per RFC 6455 §7 (`1001` on shutdown drain; `1006` never on the wire);
`Sec-Accept` uses system OpenSSL SHA-1 via the `nexa-tls::sys` boundary
(≤ 2 bounded sites, same carve-out). No extensions; no auto-negotiation.

## 7. Thread-per-connection fallback plan (design §7)

Default transport unchanged (`TransportKind::Blocking`); reactor is opt-in
via builder + `reactor` feature; both transports share `handle_connection`;
config additive only (existing configs stay valid); flip of the default =
later owner ADR + 13H evidence — explicitly **out of scope** here.

## 8. H-4 note (design §6)

Recorded as input to the ADR-0010 scope discussion only: reactor work is
orthogonal to incremental-compilation granularity; no claim is made; no
ADR-0010 edit performed; closure stays with ADR-0010 / a future phase / 13H
harness method. PD-12 preserved (no performance claims).

## 9. Exit gates recorded for 13B (impl gates — not satisfiable in this session)

1. Reactor correctness suite (partial reads/writes, EAGAIN, hangup races,
   stale-token deregistration) — 13B-impl-1/2.
2. Bounded-thread soak vs baseline **parity** run (both transports) —
   13B-impl-2/5.
3. TLS handshake e2e (system trust + `with_ca_file`; wrong-cert fail;
   missing-OpenSSL fail-closed) — 13B-impl-3.
4. WebSocket conformance vectors (101/400/403 matrix, §5.6 of design) —
   13B-impl-4.
5. ASan/UBSan on generated C unaffected (no generated-C changes in 13B) —
   re-verified in CI at impl heads.
6. Both baselines green at every impl head (1.100.1 local + CI MSRV 1.97.0).
7. ADR-0018/0019 supersession recorded (status lines at acceptance).
8. `SECURITY_REVIEW.md` boundary table updated **at impl time** (13B-impl-5) —
   not edited in this session.

## 10. Proposed 13B-impl sub-milestone plan (design §8)

| Step | Scope | Exit evidence |
|---|---|---|
| **13B-impl-1** | `nexa-reactor` crate (Linux epoll TU; registry; generation tokens; wakeup fd); inventory baseline extension + per-call-site records; `UNSAFE_INVENTORY.md` regenerated | Reactor correctness suite green; inventory CI green; ≤ 12 new sites or hard stop; `nexa-async` untouched |
| **13B-impl-2** | `reactor` feature in `nexa-http`; `TransportKind` config; reactor→wake→worker path; fallback byte-identical | `reliability.rs` matrix green on both transports; soak parity recorded |
| **13B-impl-3** | TLS termination in `nexa-http` (`tls` feature becomes real): `with_tls`, fail-closed startup, blocking workers | TLS e2e gates §5; boundary table row updated (authorized edit point) |
| **13B-impl-4** | WebSocket minimal server (`ws` feature): §5 handshake/codec/close; route opt-in; conformance tests | §5.6 vectors green |
| **13B-impl-5** | ADR-0053 Proposed → Accepted (owner sign-off); supersession of ADR-0018 §1/ADR-0019 recorded; boundary table final; baselines + CI green; report | CI green; baselines 166/1350/0 (or explained delta) |

13B-impl-1 blocks all. 13B-impl-2/3 order-independent; both precede -4.
**This session stops after this report; 13B-impl-1 is NOT started.**

## 11. Preserved state / non-claims

- RC tag `9d9814b` untouched. PR #49 open, unmerged. `recovery/13c-animations-096042d-drifted` local-only, untouched.
- PD-2 (wording), PD-3/PD-7/PD-11/PD-14 preserved; E0910/B-1 unchanged; X-29 OPEN; 13C-pending-future OPEN (now unblocked by 13B existing, still OPEN).
- OQ-RND-05 / OQ-ANI-03 stay RESOLVED (not re-litigated). No new OQ resolved — 13B is not an OQ-resolution item.
- No release/marketing claims; no throughput superiority claims (13H method required); kqueue unverified (no macOS) — recorded as `BLOCKED-resource` for macOS verification; no removal of thread-per-connection; PD-2 not amended; SECURITY_REVIEW.md unchanged in this session; test baselines unweakened (no tests deleted or relaxed).
- The unverified 13C report claim ("rollback incident recorded in the PR-body trail") remains unverified and is not repeated here.
- Known doc gap (not this session's to fix): `docs/decisions/README.md` index omits ADR-0047…0052; ADR-0053 appended alongside.

## 12. Handoff to 13B-impl-1 (when commissioned)

1. Owner reads ADR-0053 + this design; answers the five open questions
   (ADR-0053 §Open questions) — minimum required: acceptance of the carve-out
   (≤ 12 sites, zero `unbounded`), `libc` policy, and kqueue disposition.
2. 13B-impl-1 implements **only** the reactor crate + inventory extension.
   No HTTP wiring, no TLS, no WS in -impl-1.
3. Baseline re-verification at the 13B-impl-1 head (1.100.1 local + CI
   MSRV) is a gate; expected 166/1350/0 + new reactor tests.
4. Push to `arena/7debe82d-nexa`; no force-push; PR #49 stays unmerged for
   the owner.

## 13. Verification performed this session

- HEAD/branch check; drift incident #2 detected and recovered (§0); worktree
  clean at `7852482` after reset; no frozen-crate edits (design is
  docs-only).
- Baseline re-run at clean `7852482` (§1): **166 / 1350 / 0, CARGO_EXIT=0**.
- Read on disk: `PHASE_13_PLAN.md` §5.13B (+ §5.13C dependency note, U-1,
  F-12D-03/H-4 rows), ADR-0018, ADR-0019, `ASYNC_MODEL.md`/`RUNTIME_API.md`
  scope sections, `nexa-tls` (lib.rs/sys.rs/build.rs), `nexa-http`
  (lib.rs/server.rs/config.rs/Cargo.toml), `nexa-net` (`Transport` trait),
  `unsafe_baseline.json`/`UNSAFE_INVENTORY.md` totals, `SECURITY_REVIEW.md`
  §5 boundary table (read only — not edited), ADR-0052 (format precedent),
  `PHASE_13_13A_DESIGN.md` (format precedent), `docs/decisions/README.md`.

## 14. Commit record (this session)

- Commit A (single step: docs + report in one commit): ADR-0053 (Proposed) +
  `PHASE_13_13B_DESIGN.md` + `docs/decisions/README.md` index row + this
  report. Pushed to `arena/7debe82d-nexa` (push status recorded at end of
  session). No other files changed; frozen crates untouched; `/tmp` artifacts
  are volatile and not committed.
