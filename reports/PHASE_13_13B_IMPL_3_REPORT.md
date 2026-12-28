# Phase 13B-impl-3 Report — WebSocket (RFC 6455 minimal) — **BLOCKED**

- **Date:** 2026-12-28
- **Branch:** `arena/7debe82d-nexa` (HEAD at session start: `32d8ce8`)
- **PR:** #49 (open; merge = owner; never merged here)
- **Commission:** 13B-impl-3 (brief 2026-12-28). Plan-normative:
  `docs/architecture/PHASE_13_PLAN.md` §5.13B requirement 3 (WebSocket
  RFC 6455 minimal server, opt-in, 403 on non-upgrade, no subprotocol
  auto-negotiation). Design-normative: `docs/architecture/PHASE_13_13B_DESIGN.md`
  §5 (+ allowlist §8). ADR-0053 (umbrella; WS portion accepted for
  impl-3 scope this session — see §4). Owner decisions PD-21…PD-24
  (`docs/release/PHASE_13_DECISIONS.md`).
- **Status: BLOCKED — implementation not started.** Owner decision
  PD-22 (impl-3 unsafe cap: **zero new sites expected**) conflicts with
  the normative vehicle for the `Sec-WebSocket-Accept` key
  (ADR-0053 decision 7 / design §5.2: system OpenSSL `EVP`/`SHA1` via
  the `nexa-tls::sys` boundary, *“no in-tree SHA-1, no new vendored
  dependency … ≤ 2 bounded extern sites”*). The existing boundary has
  **no SHA-1/EVP symbols**, so the ADR-conformant implementation
  *requires* new bounded extern sites (+ one calling `unsafe` block).
  Per PD-22’s own rule, that is **STOP → BLOCKED with exact enumeration
  + owner question** (§7). No WS code is committed; the `ws` feature
  remains non-existent; default behavior is byte-identical to 32d8ce8.

---

## 0. Pre-conditions

### 0.1 Drift recovery (incident #5, 2026-12-28)

Same external `.git` rollback class as incidents #1–#4. At session
start, HEAD was found at **`15229c3`** (= `main` merge commit) on
`arena/7debe82d-nexa` with a dirty tree. Recovery (same playbook,
no force-push / history rewrite):

1. Backup: `/tmp/nexa-13b3-backup/drift5.patch` (366,544 B),
   `drift5.status` (162 paths). `/tmp` is volatile — not durable.
2. `git fetch origin arena/7debe82d-nexa` → `32d8ce8` (as expected).
3. Content-equality verification: all **62 modified** tracked files and
   **100 untracked** files byte-identical to `origin/arena/7debe82d-nexa`
   (verified via `git show` + byte compare). **Zero CONTENT-DIFFERS.**
4. `git reset --hard origin/arena/7debe82d-nexa` → clean `32d8ce8`.

### 0.2 Toolchain provisioning (1.100.1)

`/tmp` had been wiped again (impl-2’s venv/targets gone; verified).
Recreated via `python3 -m venv /tmp/venv1100 && pip install rustc-bin==1.100.1`
(split wheels: `rustc-bin` + `rustc-bin-driver` + `rustc-bin-llvm`);
`rustc/cargo/rustdoc` 1.100.1 verified. 1.97.0 has no PyPI wheel; MSRV
1.97.0 evidence remains CI-authoritative (owner-accepted, PD-14).

### 0.3 Baseline verification (exact match)

At clean `32d8ce8` (before any change):

| Metric | Result |
|---|---|
| Rust 1.100.1 (`--workspace --locked --offline -j 2`, bfd RUSTFLAGS) | 170 targets / **1360 passed / 0 failed** |
| of which doctests (RUSTDOCFLAGS bfd recipe) | included in the 170 |
| **Reconciliation vs 13B-impl-2 report** | **exact — 1360/0, 170 targets (1290 non-doctest + 70 doctest)** |
| 1.97.0 | CI MSRV job authoritative (no local wheel; unchanged by this session) |
| `tools/security/unsafe_inventory.py --check` | **green — 97 sites / 37 crates** |
| Frozen parser/sema/HIR diff at session head | empty |

No mismatch; no per-suite delta to explain.

## 1. Step commits

1. `eb60358` — PD-21…PD-24 recorded (docs-only). Pushed (CI triggered).
2. `b6d2d55` — ADR-0053 amended: WS portion **Accepted for 13B-impl-3
   scope only**; decisions index updated (docs-only). Pushed (CI
   triggered).
3. `2f54bca` — this report. Pushed. **CI green at this head**
   (OQ-1 1.100.1 incl. fmt/clippy/tests, MSRV floor 1.97.0, docs,
   supply chain, sanitizers, reproducibility, SBOM, Android/UI,
   interop).

**No code step exists** (blocked, §7). Zero source files touched;
zero tests added/removed/modified; `Cargo.lock` untouched.

## 2. Owner decisions recorded this session (PD-21…PD-24)

Recorded in `docs/release/PHASE_13_DECISIONS.md` (docs-only commit
`eb60358`), exactly as the brief states them — no editorial change in
force, only normalization:

| PD | Decision (summary) |
|---|---|
| **PD-21** | CI feature-enablement deferral — TLS/WS feature flags **not** enabled in CI in impl-3/impl-4; both feature-enabled CI runs land in **13B-impl-5** with parity/stress coverage; 13B-impl-5 proposes the exact workflow change for owner sign-off at its start. Local TLS verification stays as impl-2 established; local WS verification is impl-3’s scope. |
| **PD-22** | impl-3 unsafe cap — **zero new unsafe sites expected**; WS framing is pure Rust; any new site required ⇒ STOP → BLOCKED with exact enumeration + owner question (never silently added); existing carve-out reuse without new sites ⇒ proceed within 97/37. Open question recorded (§7). |
| **PD-23** | Feature naming follows the design — the WS feature is named **`ws`** (design §8); orthogonal to `tls`; `--features tls,ws` for composition; no other name invented. |
| **PD-24** | impl-2 mTLS enforcement (`SSL_VERIFY_PEER \| SSL_VERIFY_FAIL_IF_NO_PEER_CERT`) stays as fixed; not re-opened/re-verified in impl-3; regression observed ⇒ STOP → BLOCKED. |

Title/authority header of the decisions file updated to PD-15…PD-24.
No existing PD wording amended (PD-2/PD-11/PD-14/PD-18 verbatim).

## 3. ADR-0053 acceptance recorded (WS portion, impl-3 scope)

`docs/decisions/ADR-0053-async-reactor-tls-websocket.md` status line
amended (docs-only commit `b6d2d55`): the WS portion of the umbrella
(decision 7; design §5) is **Accepted for 13B-impl-3 scope only**,
with the SHA-1 vehicle explicitly noted as open (PD-22; §7) and impl-4 /
impl-5 remaining unauthorized. Per the commission, the umbrella suffices
— no ADR-0055 was invented (the design does not require a separate WS
ADR). Decisions index (`docs/decisions/README.md`) row updated
accordingly. ADR-0054 (TLS slice) untouched.

## 4. Unsafe inventory delta (before → after)

| | sites | crates |
|---|---|---|
| Before (`32d8ce8`) | **97** | **37** |
| After (this head) | **97** | **37** |

**Delta: zero new sites (PD-22 respected — by absence of code).**
`unsafe_inventory.py --check` re-verified green at 97/37 after the docs
commits (no source touched). Kinds: `unsafe_block` 79, `unsafe_impl` 4,
`extern_c` 12, `fn_ptr_type` 1, `unsafe_fn` 1 (unchanged). Zero
`unbounded`; `nexa-http` remains `#![forbid(unsafe_code)]`. PD-18’s
≤ 99/37 ceiling untouched.

## 5. Implementation summary — none (blocked)

Nothing was implemented. The precise reason, and the exact shape of the
blocker:

- **ADR-0053 decision 7** (normative): *“SHA-1 for `Sec-WebSocket-Accept`
  reuses **system OpenSSL** (`EVP`/`SHA1` via the `nexa-tls` `sys`
  boundary; **no in-tree SHA-1**, no new vendored dependency) —
  this adds ≤ 2 bounded extern sites under the same carve-out.”*
- **Design §5.2** (normative): `Sec-WebSocket-Accept:
  base64(sha1(key + "258EAFA5-E914-47DA-95CA-5AB5A6C58437"))`, with the
  same system-OpenSSL-via-`nexa-tls::sys` vehicle (≤ 2 bounded extern
  sites).
- **`runtime/nexa-tls/src/sys.rs` today:** no `EVP_sha1`, no
  `EVP_Digest`, no `EVP_MD`, no `SHA1` symbols. The boundary cannot
  compute SHA-1 without new extern declarations.
- **No in-tree SHA-1 exists** (verified: workspace search finds no
  SHA-1 implementation; `nexa-codegen` has a SHA-256 used by the compiler
  for cache keys — wrong hash, wrong layer; `nexa-db` has a private,
  encode-only base64 with its own RFC 4648 vectors — private, wrong
  direction; neither is reusable, and reusing compiler/runtime internals
  across layer boundaries would be its own design problem).
- **No `sha1`/`sha2`/`md*` crate anywhere in `Cargo.lock`** (verified).
  Adding one = new `crates.io` dependency ⇒ PD-7 violation (“no new
  crates.io deps in any step”).
- **PD-22 (this session, owner):** **zero new unsafe sites expected**;
  any new site ⇒ **STOP → BLOCKED** with exact enumeration + owner
  question.

Therefore the ADR-conformant path requires new unsafe sites, and the
owner-capped path forbids adding them. This is precisely the PD-22
STOP → BLOCKED case. In-tree safe-Rust SHA-1 would satisfy PD-22’s cap
but directly contradicts ADR-0053 decision 7’s “no in-tree SHA-1” and
cannot be adopted without an owner amendment to the ADR (option (ii),
§7). Proceeding anyway would be silently deviating from the normative
ADR — not authorized by the commission (“Design + ADR-0053 normative
for impl-3 … do not invent an ADR if the umbrella suffices”;
“Ambiguity → STOP → BLOCKED with exact question”).

**What is NOT blocked (implemented-ready, awaiting the §7 decision):**
the `ws` feature (default off), the opt-in per-route upgrade surface
(`403` on non-upgrade to WS routes, `400` on malformed handshakes),
strict handshake validation (GET + HTTP/1.1+, `Upgrade: websocket`,
`Connection: Upgrade`, base64 16-byte key, `Sec-WebSocket-Version: 13`,
Host), Origin fail-closed allow-list, subprotocol intersection against
the static list (omit header on no-match; `require_protocol` ⇒ `400`),
`Sec-WebSocket-Extensions` ignored, the frame codec (opcodes
0x0/0x1/0x2/0x8/0x9/0xA; RSV=0; client frames must be masked; control
≤ 125 and unfragmented; `1002`/`1009`/`1007` mapping; interleaved
control frames; strict UTF-8 on reassembled text; `max_message_bytes`
default 1 MiB / `max_frame_bytes` default 256 KiB), close semantics
(echo code, ≤ 123-byte reason, `1001` on drain, `1006` never on the
wire), ping→pong (automatic pong; no automatic ping), backpressure caps,
and the worker-path integration. None of it lands in this commit — the
slice is not partially landed; `32d8ce8` remains byte-identical in all
source trees.

## 6. Conformance evidence — none possible (no implementation)

No WS tests exist yet (deliberately — see §5). What stands today:

- Pre-existing suites unchanged and green at this head (§0.3):
  170 targets / 1360 / 0 (baseline re-measured this session).
- `nexa-http --features tls` local suite: 13/13 TLS e2e green at
  `32d8ce8` (from impl-2; untouched this session).
- Fail-before/pass-after for the WS slice cannot run: there is nothing
  to run it against. The fail-before state is trivially “green” because
  the feature is absent — the honest statement is **unverified**, not
  “passing”.

## 7. The exact blocker — owner question (enumeration + options)

**Required by the normative vehicle (ADR-0053 decision 7 / design §5.2),
minimal shapes:**

| # | Site | Kind | Purpose |
|---|---|---|---|
| 1 | `extern "C" { fn EVP_sha1() -> *const EVP_MD; }` in `nexa-tls::sys` | `extern_c` | RFC 6455 handshake hash (public, non-secret data) |
| 2 | `extern "C" { fn EVP_Digest(data: *const c_void, count: usize, md: *mut c_uchar, size: *mut c_uint, type_: *const EVP_MD, impl_: *const c_void) -> c_int; }` in `nexa-tls::sys` | `extern_c` | one-shot digest call |
| 3 | `unsafe { … EVP_Digest(…) }` wrapper call in `nexa-tls::imp` | `unsafe_block` | the actual digest |

Inventory impact: `extern_c` 12 → 14, `unsafe_block` 79 → 80 ⇒
**97 → 100 / 37 crates**. That **exceeds PD-18’s ≤ 99/37 ceiling by one
site** and exceeds PD-22’s zero-new cap by three.

Alternate single-site shape (not the ADR’s stated vehicle; deprecated in
OpenSSL 3): `extern "C" { fn SHA1(data: *const c_uchar, count: usize, md: *mut c_uchar) -> *mut c_uchar; }` + one `unsafe_block` ⇒ **97 → 99 / 37**
(exactly at the PD-18 ceiling).

**Owner question.** Given PD-22’s zero-new-site cap and ADR-0053’s
“system OpenSSL EVP/SHA1; no in-tree SHA-1” vehicle, which of these
authorizations does the owner grant for the `Sec-WebSocket-Accept` key?

- **(i)** Authorize the ADR-conformant sites above (shape a: 2
  `extern_c` + 1 `unsafe_block` ⇒ 100/37, also re-affirming or
  re-baselining PD-18; or shape b: 1 deprecated `SHA1()` extern + 1
  `unsafe_block` ⇒ 99/37), dispositions `bounded`/`justified`,
  owner-accepted at ADR-0053 scope acceptance; PD-22 cap re-set for
  impl-3 accordingly.
- **(ii)** Authorize a minimal **in-tree safe-Rust SHA-1** in
  `runtime/nexa-http` (zero unsafe, zero deps; ~70 lines; FIPS 180-1
  vectors + the RFC 6455 §1.3 worked example in tests; base64 encode/decode
  written in-tree the same way, also safe Rust with RFC 4648 vectors) via
  an **ADR-0053 decision-7 amendment** recording the vehicle change from
  “system OpenSSL EVP” to “minimal in-tree safe-Rust SHA-1 for the public
  RFC handshake hash only (never a security primitive, never for
  secrets)”; inventory unchanged at **97/37**.
- **(iii)** **Defer** the WebSocket slice (leave impl-3 blocked; impl-4
  also blocked on it per the commission’s order) until a different
  resolution is provided.

My recommendation, if the owner wants one: **(ii)** — it is the only
option compatible with the 97/37 cap and PD-18, adds no unsafe and no
dependencies, keeps the RFC 6455 security property (the accept hash is
pure interop, not a secret-dependent computation), and amends one ADR
sentence with full test-vector coverage. **(i-a)** is the
ADR-conformant-as-written option and is preferred only if the owner
insists on “no in-tree hash code of any kind”.

## 8. Preserved state / non-claims

- OQ-RND-05 + OQ-ANI-03 RESOLVED (unchanged). X-29/A-12G-07 OPEN.
  13C-pending-future OPEN. PD-2/PD-11/PD-14/E0910/B-1 unchanged;
  PD-18 ceiling untouched; PD-15…PD-20 untouched; PD-21…PD-24 added.
- RC tag `v0.1.0-rc.1` (`9d9814b`) untouched. No release claims.
- `SECURITY_REVIEW.md` untouched (impl-5 gate). Frozen parser/sema/HIR:
  zero touches. MIR untouched. PD-7: no new deps, `Cargo.lock`
  unchanged. PD-11: default behavior byte-identical (no code landed).
- `recovery/13c-animations-096042d-drifted` untouched. PD-21 defers
  feature-enabled CI to 13B-impl-5 (owner decision); no workflow file
  was edited this session.
- **No WS tests exist; no WS conformance vector has been run; “the
  handshake works” is not claimed anywhere.** No claim that anything
  was implemented. mTLS contract (impl-2) unchanged and not re-verified.
- kqueue design-only / unverified (unchanged). No throughput or
  soak claims.

## 9. Tests before → after

| Suite | Before (`32d8ce8`) | After (this head) | Delta |
|---|---|---|---|
| workspace `--locked --offline` (1.100.1) | 170 targets / 1360 / 0 | 170 targets / 1360 / 0 | 0 (exact) |
| nexa-http (no features) | 53/7/16/0 | unchanged (untouched) | 0 |
| nexa-http `--features tls` | 53/7/16/13/0 | unchanged (untouched) | 0 |
| nexa-tls | 3/0 + 7/0 | unchanged (untouched) | 0 |
| unsafe inventory | 97/37 green | 97/37 green | 0 |
| WS conformance | n/a (feature absent) | n/a | blocked (§7) |

## 10. Gates narrowed / removed / retained

- **Behavioral gates: none narrowed or removed** (no code change).
- Inventory gate: retained, green at 97/37. CI: unchanged workflows
  (PD-21). Docs gates: ADR/decisions edits are additive within their
  formats. SECURITY_REVIEW.md: untouched. PD-14 trigger: none added.

## 11. CI at this head

CI at `2f54bca`: **green** (all jobs pass; docs-only content — source
trees byte-identical to the all-green `32d8ce8`). The MSRV floor
(1.97.0) remains CI-authoritative. PD-21: no feature flags were
enabled in any workflow.

## 12. Commit record

1. `32d8ce8` — 13B-impl-2 head (baseline).
2. `eb60358` — PD-21…PD-24 (docs-only). Pushed.
3. `b6d2d55` — ADR-0053 WS-portion acceptance, impl-3 scope only
   (docs-only) + decisions index. Pushed.
4. `2f54bca` — this report. Pushed. CI green at this head.

## 13. Handoff to 13B-impl-4 and beyond

Nothing for impl-4 to consume yet — and the commission’s order
(impl-4 = HTTP reactor transport, per its numbering; WebSocket blocked
first) means **impl-4 cannot proceed either** until the WS slice
lands (the WebSocket work is the gated step). The single unblock is
the §7 owner question; on an answer, the implementation order is:

1. unblock per owner choice (i / ii / iii) — PD-22/PD-18 re-affirmation
   or ADR-0053 decision-7 amendment recorded as docs-only,
2. `ws` feature + opt-in route surface (403/400 matrix first, with the
   §7 helper),
3. codec + close semantics + fragmentation/UTF-8/masking + backpressure
   caps (pure Rust, no inventory impact),
4. integration on the blocking worker path (no reactor involvement),
5. §5.6 conformance vectors (101 happy path incl. RFC 6455 §1.3 worked
   accept-key vector, 400 matrix, 403 matrix, Origin fail-closed,
   subprotocol accept/reject, framing/close/ping-pong vectors,
   backpressure, opt-in OFF unchanged),
6. local `--features ws` and `--features tls,ws` verification (PD-21:
   CI feature-enablement stays deferred to impl-5),
7. report + owner sign-off.

Do **not** start 13B-impl-4 or anything later. Do **not** enable WS
in CI. Do **not** touch the RC tag. PR #49 stays unmerged (owner).

## 14. Verification performed this session

- Drift #5 recovery: backup → content-equality proof (62 modified +
  100 untracked, all byte-identical) → hard reset; recorded.
- Baseline re-measured at `32d8ce8`: 170 targets / 1360 / 0 (exact
  match to the impl-2 report; doctests included via the RUSTDOCFLAGS
  recipe).
- `unsafe_inventory.py --check`: green at 97/37 (re-verified after the
  docs commits).
- PD-21…PD-24 recorded verbatim in force; ADR-0053 WS acceptance
  recorded for impl-3 scope only; index updated; no other docs touched.
- No code, no tests, no `Cargo.toml`/`Cargo.lock` change; RFC 6455
  conformance not attempted; nothing verified beyond the docs commits’
  CI.
