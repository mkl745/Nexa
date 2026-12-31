# Security Review — Phase 12 (WS6/12D register lifted, PD-3 signed)
# Boundary table refreshed at the 13B closure (2026-12-30, 13B-impl-5)

> **Document status:** Created for Phase 12H (2026-12-26), lifting the Phase
> 12D findings register (`reports/PHASE_12_12D_REPORT.md` §9), the Phase
> 12B/12C disposition records, and the 12E boundary re-verification into the
> **signed PD-3 security-disposition standard**
> (`docs/release/PHASE_12_DECISIONS.md`, PD-3 addendum, 2026-12-26).
> It is a review of the *Phase 12 record*, not a penetration test, not a
> certification, and not an independent audit (plan E18 — no external
> reviewer exists; **no certification claim is made anywhere**).
> **Companion gates:** `tools/security/unsafe_inventory.py --check` (CI),
> `tools/verify/sanitizer_evidence.py --check` (CI),
> `tools/security/nesting_depth_probe.py` (CI),
> `tools/security/UNSAFE_INVENTORY.md` (generated, CI-enforced).
> **Phase 13B refresh (2026-12-30, 13B-impl-5).** §5 boundary table updated
> to the 13B state: unsafe inventory **97 sites / 37 crates** (12A's
> textual 87/36 overcount reconciled at impl-1 and extended by the
> `nexa-reactor` carve-out; **zero new sites** from the TLS, WS and
> HTTP-reactor slices); new boundary rows for the reactor transport and
> WebSocket; the HTTP/net/TLS row extended with the 13B TLS-termination
> facts. No finding status changed; all PD-3 dispositions from
> Phase 12/13B impls are preserved verbatim; **no new dispositions were
> required in impl-5** (docs/soak/parity only). This refresh does not
> re-audit Phase 12 findings and is not a certification.
> **Headline:** **zero Critical findings.** Two High findings exist in the
> lifetime of the project and both are **Fixed** (see §3). **No Critical or
> High finding stands as "Accepted residual risk"**, so no
> `Owner-approved PD-3-R<N>` line is required — none is fabricated.
> Plan §7.1 criterion 5 is met with evidence (§6).

## 1. Method

Each finding carries the PD-3 standard's required fields: ID · severity
(Critical|High|Medium|Low|Info) · owner component · disposition ·
residual-risk statement (where applicable) · next action with acceptance
criteria + owner + milestone · RC-blocking? · expiry / revisit criterion.
Sources: 12B §5 (PD-10), 12C §4–§6, 12D §5–§9, 12E §4–§7, 12G §12.3.
Severity uses the plan's vocabulary (compare PD-10: silent data loss in a
user-facing command = High / RC-BLOCKER).

## 2. Headline findings register (Phase 12 lifetime, closed or open)

| ID | Component | Severity | Disposition | RC-blocking? |
|---|---|---|---|---|
| **F-12D-05** | `compiler/nexa-lexer` | **High** | **Fixed** (12D) | no (fixed) |
| **OQ-EDT-01 / PD-10** | `compiler/nexa-format` | **High** | **Fixed** (12B, fail-closed) | no (fixed) |
| F-12D-04 / PD-14 | `compiler/nexa-parser` (frozen) | Medium | Deferred (needs freeze-lift) | no |
| F-12D-01 | `runtime/nexa-db`, `runtime/nexa-ui-android` | Low | **Fixed** (12D) | no |
| F-12D-02 | `compiler/nexa-ffi` | Info | **Fixed** (12D) | no |
| F-12D-03 | 16 zero-`unsafe` crates (3 frozen) | Low | Deferred (owner: next cycle) | no |
| F-12D-06 | `runtime/nexa-tls`, `runtime/nexa-db` | Info | Deferred (fuzz coverage) | no |
| F-12D-07 | `runtime/nexa-db` (`Statement::prepare`) | Info | Accepted (no change) | no |
| F-12D-08 | `deny.toml` ignores | Info | Accepted with expiry (2027-12-25) | no |
| F-12C-1 | `.github/workflows/*.yml` | Low | **Fixed** (12C, 24 mutable refs → SHA pins) | no |
| F-12C-2 | `release-gates.yml` | Info | **Fixed** (12C, cargo-audit pinned 0.23.0) | no |
| F-12C-3 | repo content | Info | **Fixed** (12C one-time scan; standing job = W11-G2 gap) | no |
| A-12G-07 | `.github/scripts/android-emulator-verify.sh` | Low–Medium | **Documented limitation** (gate reliability; not a product defect) | no |
| A-12G-06 | `compiler/nexa` CLI (`adapter list`) | Info | Deferred (cosmetic; 12H/owner) | no |
| A-12G-01/02 | release docs | Low | **Fixed** (12G; claim accuracy) | no |
| — / PD-13 | `compiler/nexa-pkg` | Info | `OQ-PKG-02` resolved by owner (universal optional-dep locking) | no |

**Critical findings: none at any point in Phase 12.** The 12D gate
("no unowned finding; no open Critical; every High has a fix with a
regression test") was met, and the PD-3 audit below confirms it remains
met after 12E–12G.

## 3. The two High findings in detail (both Fixed — no residual)

### 3.1 F-12D-05 — lexer panic on multi-byte character after a backslash

- **Severity:** High. **Owner component:** `compiler/nexa-lexer`.
- **Impact:** process abort (panic) on a 20-byte source; violates the
  Phase-03 "never panics on malformed/truncated input" criterion;
  reachable from `nexa check`/`build`/`lsp` over untrusted source.
- **Disposition:** **Fixed** (12D). Root cause: byte-offset slicing at a
  non-char boundary after `\`. Fix: boundary-safe slicing (the pattern
  reused for F-12D-07 if ever touched).
- **Regression evidence:** `multibyte_character_after_a_backslash_does_not_panic`
  (fails on the pre-fix lexer with the exact panic; passes after);
  inputs added to the fuzz corpus; `nexa check` now emits `E0001`/`E0002`.
- **Residual risk:** none identified; the lexer is now covered by the
  in-tree mutation-fuzz harness (§7).
- **Next action:** none beyond normal maintenance. **RC-blocking?** No.
- **Expiry/revisit:** not applicable (Fixed).

### 3.2 OQ-EDT-01 / PD-10 — `nexa fmt <file>` silently deleted comments

- **Severity:** High / RC-BLOCKER (PD-10, reclassified from Medium).
  **Owner component:** `compiler/nexa-format` (whole-file formatter).
- **Impact:** silent data loss in a user-facing command — exit 0 while
  deleting every comment.
- **Disposition:** **Fixed** (12B, fail-closed). Whole-file `nexa fmt`
  refuses (non-zero exit, file untouched) whenever the input contains
  comments, in all modes (in-place, `--check`, `--stdout`). Verified again
  in 12H: exit 1, file untouched, message names `OQ-EDT-01`.
- **Regression evidence:** 12B §5 — the fail-closed tests, plus the
  documented LSP/agent localized formatting path (comment-preserving,
  ADR-0042) unaffected.
- **Residual risk:** the *feature* (whole-file comment-preserving
  formatting) does not exist — that is the documented limitation
  `OQ-EDT-01` (OPEN), bounded by the refusal. Users are never silently
  harmed; they are explicitly refused.
- **Next action:** comment-preserving whole-file formatter as a separate
  decision when `nexa-format` gains trivia preservation (ADR-0042 scope).
  Acceptance criteria: 100%-comment-conservation property tests over the
  corpus before the refusal lifts; owner: post-RC formatting workstream;
  milestone: post-RC. **RC-blocking?** No (Fixed; the refusal is
  fail-closed). **Expiry/revisit:** when ADR-0042 scope expands, or at the
  post-RC formatter milestone — whichever first.

## 4. Open items with PD-3 fields (Medium and below)

### 4.1 F-12D-04 / PD-14 — parser recursion depth (Medium, Deferred)

- **Owner component:** `compiler/nexa-parser` (frozen). **Disposition:**
  **Deferred** — recorded in `KNOWN_LIMITATIONS.md`; fix requires a
  frozen-crate change (depth counter + diagnostic) under a PD-11
  freeze-lift ADR.
- **Residual-risk statement:** stack-overflow **abort** (exit 134) on
  deeply nested expressions (measured 600/2,000/5,000-deep `((…))`;
  thresholds 128/160 levels @2 MiB stack, 512/640 @8 MiB), reachable from
  deliberately crafted input via `nexa check`. Availability-only; **no
  memory unsafety, no data corruption, no ownership impact**. Not caught by
  any diagnostic — zero diagnostics emitted.
- **Next action:** freeze-lift ADR (depth counter + limit diagnostic,
  e.g. `E09xx nesting limit exceeded`), then land with a regression test
  and re-run the sanitizer ledger. Acceptance criteria: inputs above the
  limit produce a diagnostic and non-zero exit on every supported stack
  size; inputs below it compile unchanged. Owner: post-RC Core workstream
  (12E-2) — **blocked on PD-11**; milestone: 12E-2 / post-RC.
- **RC-blocking?** No — Medium, availability-only, frozen-fence rationale
  recorded by the owner (PD-14). **Expiry/revisit:** immediately if any
  PD-14 escalation trigger fires: (1) abort reachable from non-crafted
  input (including LSP/editor/agent traffic over a legitimate project);
  (2) failure becomes silent acceptance or wrong result; (3) any
  soundness/ownership impact appears; (4) abort becomes DoS on a
  supported long-running surface compiling untrusted source.

### 4.2 F-12D-03 — 16 crates without `#![forbid(unsafe_code)]` (Low, Deferred)

- **Owner component:** 16 crates (3 frozen: nexa-parser/sema/hir).
  **Disposition:** **Deferred** to the next cycle.
- **Residual-risk statement:** all 16 crates currently have **zero**
  `unsafe` sites; the risk is prospective — a future `unsafe` block in one
  of them would not trip a crate-level lint. Mitigated today by the CI
  gate (`unsafe_inventory.py --check` fails on any unbaselined `unsafe`).
- **Next action:** add `#![deny(unsafe_code)]` (or a reviewed, scoped
  `allow`) to each of the 16; or record a per-crate justification in
  `UNSAFE_INVENTORY.md`. Acceptance criteria: `unsafe_baseline.json` shows
  a lint status of `deny`/`forbid` or an explicit justification for every
  crate; gate stays green. Owner: next post-RC hygiene cycle; milestone:
  post-RC. **RC-blocking?** No. **Expiry/revisit:** next cycle, or
  immediately when any of the 16 gains an `unsafe` site (the gate forces it).

### 4.3 F-12D-06 — `unsafe`-heavy crates unfuzzed (Info, Deferred)

- **Owner component:** `runtime/nexa-tls`, `runtime/nexa-db`.
  **Disposition:** **Deferred.**
- **Residual-risk statement:** the two `unsafe`-heavy FFI crates are not
  fuzzed; a memory-safety defect there would be found only by review.
- **Next action:** wire a fuzz job for both crates (cargo-fuzz + nightly,
  or the in-tree harness extended). Acceptance criteria: a recorded fuzz
  run with ≥ some corpus iterations and zero crashes, or a documented
  decision to remain on review-only with rationale. Owner: post-RC
  hardening cycle; milestone: post-RC. **RC-blocking?** No (Info).
  **Expiry/revisit:** at the post-RC hardening cycle, or upon any TLS/DB
  advisory in the dependency sweep — whichever first.

### 4.4 F-12D-07 — `nexa-db` byte-slice boundary (Info, Accepted)

- **Owner component:** `runtime/nexa-db` (`Statement::prepare`).
  **Disposition:** **Accepted, no change.** The slice index is derived from
  SQLite's statement-tail pointer, which stops only at ASCII terminators —
  a non-char-boundary offset is unreachable in practice; even then the
  failure mode is a panic, not UB.
- **Residual-risk statement:** a panic (not UB) if the parser path is ever
  fed a non-ASCII SQL prefix — hypothetical today.
- **Next action (if ever touched):** apply the boundary-safe pattern
  established in the F-12D-05 lexer fix; regression test with non-ASCII
  bytes before any `&str` refactor lands. Owner: whoever next modifies the
  prepare path; milestone: unscheduled. **RC-blocking?** No.
  **Expiry/revisit:** any change to the prepare path, or any SQL-input
  handling change — immediate review triggered.

### 4.5 F-12D-08 — `deny.toml` unmaintained ignores (Info, Accepted with expiry)

- **Owner component:** `deny.toml` / vendored text crates.
- **Disposition:** **Accepted with expiry** (`2027-12-25`), reviewed
  2026-12-26: `unmaintained` class only, no vulnerability; both crates are
  byte-exact vendored pins (no registry/git source in `Cargo.lock`); zero
  untrusted font input reaches them in any build path; `ignore` is per
  advisory id so new advisories still fail the gate; upgrade path recorded
  (`harfrust` + `skrifa`).
- **Residual-risk statement:** an unmaintained text-shaping/font-parsing
  stack remains in-tree until the upgrade path is executed. Risk is
  supply-chain, not code execution, in this configuration.
- **Next action:** replace rustybuzz/ttf-parser with harfrust/skrifa.
  Acceptance criteria: `cargo tree -i rustybuzz` empty; shaping conformance
  corpus (Phase 09 9E fixtures, incl. the 12G text-probe fixtures) green.
  Owner: post-RC dependencies cycle; milestone: post-RC.
  **RC-blocking?** No. **Expiry/revisit:** 2027-12-25 (hard gate in
  `cargo deny` itself) or upon the harfrust migration landing — whichever
  first.

### 4.6 A-12G-07 — Android emulator input-job flake (Low–Medium, Documented limitation)

- **Owner component:** `.github/scripts/android-emulator-verify.sh`
  (CI harness, not product). **Disposition:** **Documented limitation.**
- **Residual-risk statement:** the API 35 `Canvas pixels + 9D input` job
  failed once in six 12G observations (`dcb8123`, run `51967486188`) on an
  injected-Enter focus race, with the app's own layout/semantics/pixel
  assertions passing in the same job. A required check that reds on
  infra noise erodes the meaning of green; the gate is **not** evidence
  for device behavior under any circumstances (PD-9).
- **Next action:** fix the harness race exactly as recorded in 12G §7.4:
  replace the fixed `sleep 5` before `keyevent 66` with a wait-for-
  `NEXA_UI_OK` + `dumpsys window` focus check, then bounded retry; **never
  relax the `outcome=dispatched` assertion**. Acceptance criteria: the API
  35 input job green on ≥3 consecutive CI observations at the fixing head,
  with no assertion weakened. Owner: next-cycle Android workstream or CI
  owner. **RC-blocking?** No — the RC claims nothing about on-device input
  dispatch; the claim is emulator-only and this flake does not make it
  vacuous (five of six observed runs green at 12G heads; 12H pushes re-run
  the matrix). **Expiry/revisit:** the next CI/release cycle — if the job
  flakes again before then, re-open as blocking for *that* cycle's gate
  reliability decision.

### 4.7 A-12G-06 — `nexa adapter list` column overflow (Info, Deferred)

- **Owner component:** `compiler/nexa` (CLI printing). **Disposition:**
  **Deferred** (12H/owner recorded, not fixed in 12G or 12H).
- **Residual-risk statement:** version strings like `>=21 (API level),
  NDK r25+` overflow the 18-char field and shift columns; offset-based
  parsing misreads 2 of 7 rows. No test pins the format; correctness
  impact is nil for screen readers of the full row.
- **Next action:** print versions with no fixed width (or `--json`
  everywhere documented); add a test pinning real output. Owner: next
  CLI cycle. **RC-blocking?** No. **Expiry/revisit:** next CLI cycle, or
  upon any bug report of misparsed adapter rows — whichever first.

## 5. Boundary review summary (12D §6, re-stated with 12E confirmations)

| Boundary | Verdict (evidence) |
|---|---|
| FFI (`unsafe` inventory) | **97 `unsafe {` blocks + 1 `unsafe fn` + 1 `unsafe fn`-pointer type + 4 `unsafe impl` + 12 `extern "C"` items across 37 crates** (comments/strings blanked first; 12A's 87/28 textual count was an overcount, reconciled). 16/37 crates `forbid(unsafe_code)` (incl. `nexa-http`, `nexa-net`, `nexa-async`); `nexa-reactor` carries the 13B carve-out (≤ 12 sites, PD-18; 10 landed, all `bounded`); `nexa-tls` and `nexa-db` allow-listed; `nexa-platform/src/signals.rs` allow-listed. TLS (13B-impl-2), WS (13B-impl-3), HTTP reactor transport (13B-impl-4), impl-5 (13B-impl-5): **zero new sites each**. All tracked in `UNSAFE_INVENTORY.md`, gate-enforced in CI (`unsafe_inventory.py --check`). |
| HTTP / net / TLS | `nexa-tls` links **system** OpenSSL 3 (`libssl.so.3`, `+verbatim`); **no vendored crypto, no in-tree TLS**. No `Default` for `ClientConfig`; `verifying()`→`VerifyMode::System` (trust store + SNI hostname check); `insecure()` exists only in one test file, zero production callers; `TlsVersion::Tls12` floor is fatal-fail (no silent downgrade); missing OpenSSL → `TlsError::Unavailable`, never plaintext fallback. **13B-impl-2: TLS termination landed behind the `tls` feature (system OpenSSL via `nexa-tls`; `Server::with_tls`; fail-closed startup; SNI + hostname verification; mTLS enforcement `SSL_VERIFY_PEER|SSL_VERIFY_FAIL_IF_NO_PEER_CERT` per impl-2/PD-24 — cert-less clients fail the handshake). Blocking handshakes on workers; no TLS on the reactor** (TLS records never traverse epoll; documented). **Hermeticity limitation: OpenSSL version varies per host; no hermetic-TLS claim (PD-16); if required → new ADR.** No ALPN/resumption/hot-reload (documented limitation). |
| SQL / archives | Digest verification **before** extraction (`E0837`); staging-dir extraction; absolute/`..`/symlink/hardlink/device/FIFO rejection; bomb limits (64 MiB / 256 MiB / depth). `[sources]` denies all registry/git sources. `registry_conformance` 4/4, `trust_audit_revocation_security` 4/4, `manifest_security` 6/6. |
| Reactor transport (13B) | Opt-in only: `nexa-http` `reactor` feature (off by default); `TransportKind::{Blocking (default), Reactor}` via `ServerBuilder::with_transport`; thread-per-connection remains default (PD-11/PD-19). Level-triggered epoll (`EPOLLIN|EPOLLOUT|EPOLLRDHUP` + `ERR|HUP`), 50 ms wait cap, `WakeHandle` shutdown; accepted fds restored to blocking mode; **no epoll-driven data-plane I/O** (request reads/writes stay on blocking workers). Non-Linux Unix → fail-closed (`ReactorError::UnsupportedPlatform`); Windows → `compile_error!`. kqueue design-only / **unverified** (PD-17; no macOS runner in-sandbox). Zero new unsafe (audited carve-out reused). Feature-enabled suites are local evidence for impl-2…4; CI-enforced from 13B-impl-5 via the `feature-enabled-13b` job (PD-27). |
| WebSocket (13B) | RFC 6455 minimal, behind the `ws` feature (off by default): handshake (101/400/403 matrix), text/binary frames, ping/pong, close semantics (§7), fragment reassembly + 1 MiB message cap, control frames ≤125 B unfragmented, UTF-8 validation (1007), RSV zero + opcode allow-list (1002), **no extension negotiation** (no `permessage-deflate`), **static subprotocol allow-list only** (absent config ⇒ header omitted; route requiring subprotocol fails closed 400), Origin allow-list fail-closed. **SHA-1 for `Sec-WebSocket-Accept` is in-tree safe Rust (PD-25; FIPS 180-4 vectors; WS handshake only; no other in-tree crypto authorized — PD-25).** Client frames MUST be masked (1002). WS over TLS rides the same worker path (`tls,ws` composition). |
| Plugin broker | Six `PLUGIN_SECURITY.md` §3.2 residual risks reviewed: implemented vs designed separated; Wasm memory isolation is the boundary; OS secondary sandbox (`OQ-PLG-02`) **absent — designed**; plugin host is reference-only, non-default, `E0846` fail-closed (PD-4). |
| Agent API / redaction | Write-gated (`--allow-writes`) with read-only default; ADR-0009 redaction active; pre-image/rollback semantics documented; no silent write path exists. |
| Deserialization | NIDL/generated decoders are derive-based, bounded (nesting ≤64), strict-UTF-8, duplicate-key rejection; no polymorphic construction; JSON `unknown fields` default-reject. |
| Secrets | 12C content scan: 1,213 text files, 5 candidate matches — all synthetic fixtures; no `.env`, keystores, `id_rsa*`, workflow `secrets.*` anywhere. No standing scan job (W11-G2 gap, recorded). |
| Vendored code | `vendor/**` byte-exact, provenance-documented, `deny.toml` governs; feeds nothing untrusted at build time. |
| Workflows | `permissions: contents: read` ×3 workflows (ci.yml gains one opt-in job `feature-enabled-13b`, PD-27; existing jobs unchanged in scope); 41/41 actions SHA-pinned; no `pull_request_target`; no `secrets.*`; artifact uploads are scoped (no workspace globs). Feature-enabled job failures are real (no `continue-on-error`); system OpenSSL 3 presence checked explicitly. |
| Packaging/lock | `Cargo.lock`: 53 packages, zero `source =` lines; regenerated byte-identical under both toolchains (12C). PD-13: optional deps always locked (feature-invariant). |
| Sanitizers | 21 test files run sanitizer-instrumented generated C (159 tests); 23 `ASAN_OPTIONS` sites (20 leak-checking, 3 suppressed — both suppressions are process-lifetime arena harnesses, listed exactly in `SANITIZER_EVIDENCE.md`); ASan/UBSan legs green in 12E and in the `release-gates.yml` sanitizers job. |

**13D-impl-1 refresh (2026-12-30, PD-40/PD-41).** The inventory line above is superseded by PD-40: **104 sites / 38 crates**, 17/38 crates `forbid(unsafe_code)` (incl. `nxr-web`); `extern "C"` items now 19 (12 + 7 `nxr_web_*` wasm export symbols). The 7 new sites are FFI export symbols with safe bodies (no import blocks anywhere in the pull boundary), baselined as **FFI export** (`bounded`, `accepted`, PD-41): the JS host pulls bytes from WASM linear memory before the next export call; no pointers retained across calls; single-threaded wasm. Revisit criterion: if the host contract changes (retained pointers, streaming with held references), the sites are re-classified in their own PD-3 record before merge. **Zero new unsafe operations** (no `unsafe` blocks/fns/impls in `nxr-web`; crate is `#![forbid(unsafe_code)]`). Option-2 scanner refinement deferred (OQ-INV-01, PD-42) — the cap bookkeeping is enforced by the baseline; this is a scanner-visibility limitation, not a security finding. §6 outcome unchanged: no Critical/High; no new residual-risk acceptance.

## 6. PD-3 audit outcome against plan §7.1 criterion 5

Criterion: *"Security register complete: every finding has owner and
disposition; no P0/P1 without an accepted disposition (wording per PD-3)."*

| Check | Result |
|---|---|
| Every finding in §2–§5 has an owner (crate/workflow/doc) | **yes** |
| Every finding has a disposition from the PD-3 vocabulary | **yes** |
| Zero Critical findings | **yes** (none found in any phase) |
| Every High finding Fixed, or Accepted residual risk with explicit owner sign-off + controls + revisit | **yes** — both Highs (F-12D-05, PD-10/OQ-EDT-01) are **Fixed**; no Accepted-residual-risk High exists |
| Any Critical/High "Accepted residual risk" | **none — therefore no `Owner-approved PD-3-R<N>` line is required; none is invented** |
| Residual-risk statements present for Deferred/Documented/Accepted items | **yes** (§4) |
| Expiry/revisit criteria present | **yes** (F-12D-04 via PD-14 triggers; F-12D-03/06/07/08; A-12G-06/07) |
| Next actions carry acceptance criteria + owner + milestone | **yes** (§4) |

**Criterion 5: met with evidence.** This conclusion was not available
before PD-3 was signed (12G §11 recorded it unsatisfiable by construction);
the signature plus this audit closes it.

## 7. What this review does *not* cover (anti-claims)

- No external/independent security review (plan E18); no certification of
  any kind; no formal methods; no memory-safety proof for the fenced Core
  debts (PD-2 governs the wording: "ownership/borrowing checked safe
  subset", with P0.1/P0.2/P0.3/P1.1 + `E0920` as explicit non-claims).
- No fuzzing of the two unsafe-heavy crates at scale (F-12D-06); no
  second-host build; no RustSec live query (CI job exists; sandbox
  cannot reach the advisory DB — deny.toml review was evidence-based).
- No device, macOS, Windows or iOS testing anywhere in this record
  (PD-9); Android evidence is emulator-only CI (A-12G-07 applies).
- No claim about future releases; this document describes this head only.

## 8. Owner approval lines

None required by this register (no Critical/High accepted residual risk).
The absence is the finding — recorded here so it is auditable rather than
silent: `Owner-approved PD-3-R<N>` lines would appear in this section had
any existed.
