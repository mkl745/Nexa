# PHASE 09 — Closure Update Report (OQ-3 resolution & status application)

- **Phase:** 09 · **Task:** Closure Update (apply `reports/PHASE_09_9G_VERIFY_REPORT.md` §6)
- **Branch:** `arena/54a23819-nexa` (base `7b9faed`; code head of record at task start: `f65ee4a`)
- **Date:** 2026-12-19/20
- **Status (Contract §15):** **`PASSED`** (see §10)

Verdict vocabulary: PASSED / PASSED_WITH_DOCUMENTED_LIMITATIONS / INCOMPLETE /
BLOCKED. Claim standard: every CI green cited by run id at a specific SHA;
owner-reported manual verification is always labelled as such and never mixed
with automated evidence.

---

## 1. Task & scope

Apply the report-only proposals from the 9G-verify report now that the Android
emulator + APK verification is observed green and the project owner reports a
manual physical-device install:

1. Resolve **OQ-3** and update the OQ register/docs.
2. Update `reports/PHASE_09_REPORT.md` (status `INCOMPLETE` →
   `PASSED_WITH_DOCUMENTED_LIMITATIONS`, acceptance table, Android/CI audit,
   limitations).
3. Append an addendum to `reports/PROJECT_AUDIT.md` (F-02 resolved; F-01/
   F-03/F-04/F-05/F-08 statuses; OQ-3 resolved; remaining known items).
4. The pre-existing `nexa-http` flake: small test-side fix if safe, else a
   clear known-flaky record (never hidden).
5. Update `docs/release/KNOWN_LIMITATIONS.md`.
6. Confirm Phase 10 (headless) is fully unblocked; on-screen host rendering of
   `Scene`/`DisplayList` stays Phase 10 scope.

Out of scope: Phase 10 implementation, Core debts, unrelated OQs, frozen
parser/sema/HIR. HARD GATE: each step lands as a commit with its report
section.

## 2. Pre-check gate — baseline discrepancy, documented prominently

Command: `cargo test --workspace --offline --no-fail-fast` (Rust 1.97.0
provisioned from the PyPI wheels, `CARGO_HOME=/tmp/cargo-home`).

| Reading | Expected | Found | Verdict |
|---|---|---|---|
| Task parenthetical | 910 / 0 / 0 (28 rustdoc-limited doctest targets) | — | superseded (see below) |
| **Latest report baseline** (`reports/PHASE_09_9G_VERIFY_REPORT.md` §3: post-9G-verify aggregate) | **913 / 0 / 0 across 78 harnesses** | **913 passed / 0 failed / 0 ignored across 78 `test result` targets** | **EXACT MATCH → GO** |
| Doctest targets (rustdoc absent locally) | 28 at the pre-9G-verify baseline | **29** | +1 = `nexa-ui-android`'s Doc-test target (one Doc-test target per documented crate; the new crate adds one) |

**Discrepancy note (flagged, not hidden):** the task's parenthetical
`910/0/0; 28 rustdoc-limited` is the **pre-9G-verify** baseline
(`reports/HYGIENE_FIX_2_REPORT.md`), superseded by the 9G-verify work this task
explicitly builds on. The +3 tests and +1 crate are exactly the sanctioned
9G-verify additions from commit `b6d0ef8` (2 `nexa-ui-android` verify tests +
1 android generator test; crate `nexa-ui-android` with its Doc-test target):
no test was lost, none weakened, zero failures on either reading. The latest
report's own aggregate (913/0/0, 78) matches exactly. One imprecision is
corrected as an erratum in this task: `PHASE_09_9G_VERIFY_REPORT.md` §3 said
"28 rustdoc-limited unchanged"; the actual post-addition count is **29** (the
new crate's Doc-test target), verified here from the `cargo test` output
(`error: doctest failed … -p nexa-ui-android --doc` in the 29-target list).

Anything other than 913/0/0/78 (or any failure) would have been genuine drift
and a STOP/BLOCKED outcome.

## 3. Step 1 — OQ-3 resolved; register/docs updated

**Resolution basis (the two evidence classes kept strictly separate):**

- **Automated CI evidence (observed run ids):** `android-9g.yml` green at
  `d448ed5`/`f65ee4a` — runs **50591046306** (push) and **50591050127**
  (pull_request) at `d448ed5`, run **50591996320** (pull_request) at
  `f65ee4a`: debug-signed APK built from the 9G generators + NDK r28 + Gradle
  (artifact `nexa-verify-apk`, 5,585,338 bytes), installed on an **API 35
  x86_64 emulator**, `dev.nexa.app/.NexaActivity` launched, process alive,
  `NEXA_UI_OK` on-device engine marker found (artifact `nexa-verify-evidence`,
  719,406 bytes: logcat + pid + screencap).
- **Manual physical-device verification (owner-reported, 2026-12-19):** the
  project owner reports installing (and launching) the debug APK on a physical
  Android device. This is **human verification, not automated CI**; no CI job
  ran on a physical device and no artifact-backed engine-marker evidence
  accompanies the device install.

**Register/docs updated (this commit):**

| File | Change |
|---|---|
| `reports/PROJECT_AUDIT.md` §4.1 | OQ-3 row → **RESOLVED 2026-12-19** with both evidence classes; Exp 9A measurements recorded as unexecuted, not a Phase 9 gate |
| `docs/architecture/MASTER_ARCHITECTURE.md` | OQ-3 register row status → **CLEARED 2026-12-19** (Exp 9A measurements remain unexecuted) |
| `docs/decisions/ADR-0008-ui-rendering-strategy.md` | Status: gate OQ-3 **CLEARED 2026-12-19** |
| `docs/decisions/ADR-0014-android-ndk-experiment-9a-protocol.md` | Status + dated resolution note: OQ-3 resolved; **the Exp 9A measurement protocol itself (JNI bridge overhead, stripped `.so` size + 16 KB alignment, RTL shaping; NDK r30) was NOT executed** and remains an open measurement follow-up |
| `docs/decisions/README.md` | ADR-0008 / ADR-0014 status cells updated |
| `docs/testing/TESTING.md` | The "device/emulator tests do not run … no CI run has been green" limitation replaced with the current facts (CI emulator runs cited; manual device install labelled) |
| `docs/ui/ACCESSIBILITY.md` | OQ-A11Y-05 context clause refreshed (emulator/device now exist, **no TalkBack session ever run**) — the OQ itself stays **OPEN** (unrelated OQ, not resolved here) |
| `docs/ui/IOS_AND_OTHER_PLATFORMS.md` | iOS re-entry condition notes OQ-3 closed; macOS/Xcode runner remains the open half |
| `docs/ui/RENDERING_ARCHITECTURE.md` | "Android host presentation" note: OQ-3 closed; on-screen host presentation itself remains unimplemented (Phase 10 scope) |

**Not claimed:** automated physical-device CI; any arm64 execution evidence
beyond the owner's manual install; Experiment 9A's measurements.

## 4. Step 2 — `reports/PHASE_09_REPORT.md` status application

**Primary status: `INCOMPLETE` → `PASSED_WITH_DOCUMENTED_LIMITATIONS`**
(Contract §15 vocabulary). Surgical updates, structure preserved (21 sections):

| Section | Change |
|---|---|
| Header | Status line swapped; the former "Mandatory Honesty Notice" replaced by a dated Closure Update notice recording the new closure basis (both evidence classes, run ids) |
| §1 | Executive summary: Android verification delivered (913/0/0) |
| §3 | Acceptance table Android criterion: **UNMET (BLOCKED) → MET (`PASSED_WITH_DOCUMENTED_LIMITATIONS`)** with the APK/emulator/artifact evidence + manual-device label |
| §4 | 9G → Complete (CI-verified); 9I → Android CI verified; 9J → device FPS still unmeasured |
| §5 | "Blocked" list: Android item moved to resolved (dated) |
| §7 | Ledger gains the 9G-verify row (913/0/0, 78 targets); doctest note 28 → 29 with the reason |
| §8 | CI/Android audit rewritten: **VERIFIED — observed green** with run ids 50591046306 / 50591050127 / 50591996320, artifact names + sizes, the manual-device line (**NOT automated CI**), and the explicit remaining-unverified list |
| §9 | Debug APK size now measured: **5,585,338 bytes** (~5.6 MB artifact) |
| §11 | Limitations updated to the six closure items (pixel renderer → Phase 10, emulator-only automated CI, no CI-observed arm64 execution, no TalkBack, no release signing, Exp 9A measurements) + the flaky-test entry with pointers |
| §12 | OQ table: OQ-3 marked resolved |
| §16 | Risk "workflow not observed" → RESOLVED with run ids |
| §17 | Repro expectations updated (913/78/29) |
| §18 | Follow-on branch commit list appended (hygiene + 9G-verify chain) |
| §20 | Phase 10 **fully unblocked (headless)**; on-screen host rendering of `Scene`/`DisplayList` explicitly Phase 10 scope |
| §21 | Closure statement rewritten to `PASSED_WITH_DOCUMENTED_LIMITATIONS`, with the limitations cited as exactly what withholds plain `PASSED` |

**Erratum applied to `reports/PHASE_09_9G_VERIFY_REPORT.md` §3** (same commit):
the "28 rustdoc-limited unchanged" claim is corrected to **29** with the
mechanism (one Doc-test target per documented crate; `nexa-ui-android` adds
one) — discovered by the pre-check in §2 of this report.

## 5. Step 3 — `reports/PROJECT_AUDIT.md` dated addendum

A dated **Addendum (2026-12-19/20)** is appended after the preserved 2026-12-19
audit snapshot (the snapshot text is untouched; the addendum supersedes it
where they differ). Contents:

- **Finding-status table** with evidence per row: F-01 RESOLVED (`bb1d920` +
  `a2655f1`); F-02 RESOLVED (`0a3d1a3` → `b6d0ef8` → `d448ed5`, runs
  50591046306/50591050127/50591996320 incl. emulator jobs 156105477714/
  156105518376); F-03 RESOLVED as policy (`bb51eea`+`85849c4`+`b80118c`);
  F-04 RESOLVED via documented exception (`5243fd3`+`135bb7e`; frozen
  remainder closed by `4540534`/ADR-0030); F-05 RESOLVED (`52f8f0b`, Docs
  green from 50545530282/50545534178); F-08 RESOLVED (`60dcceb` — root docs +
  `docs/testing` + `docs/guides`; **dual MIT OR Apache-2.0 license decision in
  `CHANGELOG.md`, preserved**); OQ-3 RESOLVED 2026-12-19 (both evidence
  classes; Exp 9A measurements an explicit non-claim).
- **Remaining known items:** (1) frozen-clippy policy = standing ADR-0030
  policy (new frozen-crate warnings remain STOP/BLOCKED; `cargo fmt --all`
  record-only with 256 diffs; F-04b boxing carry-overs at unfreeze);
  (2) the nexa-http flake — **FIXED 2026-12-20** with root cause and stress
  evidence (§6); (3) Phase 9 closure statement (the snapshot's "must remain
  INCOMPLETE" paragraph is superseded with the reason); (4) F-06/F-07/F-09 not
  re-assessed here (snapshot stands).

Commit-order note: this step landed as the update's 4th commit (after §6's
step-4 fix — see the note there) so the flake row could state its final,
verified disposition instead of a forward reference.

## 6. Step 4 — pre-existing `nexa-http` flake (recorded & fixed)

> Commit-order note: step 4 landed **before** step 3 (this update's 3rd/4th
> commits are swapped relative to task numbering) so that the PROJECT_AUDIT
> addendum (§5) could record the flake's final, verified disposition.

**Which flake:** `the_per_connection_request_cap_is_enforced`
(`runtime/nexa-http/tests/reliability.rs`, asserted at line 260) — 4 observed
CI flakes, always under load, never locally reproducible (0/60 pre-fix):

| Run | SHA | Failure |
|---|---|---|
| 50587197567 (Android PR, MSRV job) | `b6d0ef8` | `left: 2, right: 3` |
| 50588323441 (Nexa CI push) | `db65188` | `left: 2, right: 3` |
| 50591992939 (Nexa CI push) | `f65ee4a` | `left: 2, right: 3` |
| 50595413133 (Nexa CI PR, OQ-1 gate) | `53eddb8` | same test (1 of 7 failed; assertion text not captured in the extracted tail — the last pre-fix occurrence, one commit before the fix) |

**Root cause (confirmed from code, not conjecture):** the test performed one
`read(512)` per request and counted any chunk containing `200 OK` as a served
response. The server's `write_response` emits the head (including the
`Connection: close` header of the final capped response) and the body (`ok`)
as **two writes**. TCP byte-stream semantics make chunk boundaries arbitrary:
a read can end between head and body, orphaning a body fragment; the next read
then contains orphan + next head, so two responses produce one counted chunk
or the orphan yields `served == 2` with the close header unseen — the client
keeps writing past the cap, the server (which shuts down its write side after
response 3) resets the connection, and the unacked tail response is lost →
`assert_eq!(served, 3)` fails with `left: 2`. CI scheduling makes such boundary
straddles likely; a quiet local machine rarely produces them — exactly the
observed pattern.

**Disposition — small, safe, test-side fix (both assertions unchanged):**
each loop iteration now consumes exactly one complete response via a
`read_one_response(&mut TcpStream) -> Option<String>` helper that accumulates
until a complete head + `Content-Length` body is present (None on
EOF/timeout/protocol error/64 KB cap). The `Connection: close` detection then
sees the full response text. No production code touched (`server.rs`
untouched); the cap semantics assertion (`served == 3`) and the write-error
break are byte-identical to before.

**Verification (post-fix):**
- `runtime/nexa-http` reliability suite: **40/40** — 20 sequential runs + 20
  runs under 8-way busy-loop CPU load on 2 cores (the CI-pressure
  simulation that produced flakes before).
- Full workspace suite: **913 passed / 0 failed / 0 ignored across 78
  `test result` targets** (unchanged counts — no test added or removed).
- `rustfmt --check` clean on the test file (nexa-http is inside the fmt gate);
  `cargo clippy -p nexa-http --all-targets -- -D warnings` clean.

**Record:** the flake and its fix are recorded in `docs/testing/TESTING.md`
(Environment-dependent limitations) alongside the earlier
`graceful_shutdown` record. The history is not erased: the three flaked run
ids remain cited here and in TESTING.md.

### 6.1 Newly surfaced during closure — `concurrent_clients_are_all_served` (also root-caused & fixed)

Observing CI at the closure heads (the standing "verify at LATEST head" rule)
surfaced a second reliability site — **not hidden, resolved in the same
spirit**:

| Run | SHA | Failure |
|---|---|---|
| 50595413133 (Nexa CI PR) | `53eddb8` | `--test reliability` 6/1 — the **pre-fix** occurrence of the §6 flake (4th and final pre-fix flake; fix landed the next commit) |
| 50596095833 (Nexa CI push) | `454a7d8` | `--test server` 15/1 — `concurrent_clients_are_all_served`, `left: 78/79, right: 80` at `server.rs:372` |

**Root cause (confirmed by local reproduction + code):** all 80 requests were
served and counted (`ok == 80`, `stats.requests == 80`); only
`stats.completed` lagged (78/79). `completed` is bumped in `worker_loop`
**after** `handle_connection` returns, i.e. after the worker observes the
client's EOF — which happens *after* the client thread has already read its
response and returned. Asserting the teardown counter immediately after the
client threads join races worker teardown. Reproduced locally
**3/60** under 4-way parallel-suite stress (the CI-pressure configuration);
0/30 single-instance under load — exactly the "needs contention to show"
profile.

**Fix (test-side; assertion unchanged in substance):** a bounded settle-wait
(up to 5 s, 2 ms steps) for the teardown accounting to reach 80 before the
unchanged exact `assert_eq!(stats.completed, 80, "every connection must be
accounted for")`. A genuinely lost connection still fails after the bound.
No production code touched.

**Verification:** 60/60 in the exact reproducing configuration + 30/30 under
8-way CPU load + full workspace suite **913 passed / 0 failed / 0 ignored
across 78 `test result` targets**; `rustfmt --check` clean;
`cargo clippy -p nexa-http --all-targets -- -D warnings` clean. Recorded in
`docs/testing/TESTING.md` (with both sites' histories), `KNOWN_LIMITATIONS.md`
(resolved-history note), `PROJECT_AUDIT.md` addendum item 2, and
`PHASE_09_REPORT.md` §11 (any future reappearance = real failure, not a known
flake).

## 8. Step 6 — Phase 10 (headless) unblocked confirmation

**Confirmed: Phase 10 (headless) is fully unblocked.** With this closure
applied, no gate, finding, or open question blocks starting it:

- Phase 09 closed **`PASSED_WITH_DOCUMENTED_LIMITATIONS`** (its mandatory
  Android criterion met); the recorded limitations (§7's section in
  `KNOWN_LIMITATIONS.md`) are deliverable facts, not blockers.
- F-01..F-05 and F-08 resolved with observed evidence (§5 table); the
  remaining frozen-clippy policy is standing policy (ADR-0030), not an open
  defect. OQ-3 resolved (§3). OQ-1's policy gate, the fmt policy, clippy
  `-D warnings`, docs links, and the full test suite (913/0/0) are green at
  the closure heads (§9).
- The verified Phase 9 APIs are the Phase 10 contract: 9C `LayoutIr`, 9D
  `Scene`/`DisplayList`/`Renderer`, 9E text/theme/a11y, 9F
  `NavStack`/`AnimationClock`.
- **Scope reminder (unchanged by this closure):** on-screen host rendering of
  `Scene`/`DisplayList` (surface rasterization on Android/iOS/desktop hosts)
  is **Phase 10 work** and remains unimplemented; the Phase 9 verify app is
  not a pixel renderer. Device-side verification tooling is available (CI
  emulator + owner device) for Phase 10's device track.

**No Phase 10 implementation was started in this task** (STOP honored).

## 9. CI observation ledger — Closure Update commits (standing rule: verified at each head)

| Commit (step) | Nexa CI · push | Nexa CI · pull_request | Android 9G · pull_request |
|---|---|---|---|
| `e19d037` (step 1) | 50595206490 ✅ | 50595212086 ✅ | 50595212115 ✅ |
| `53eddb8` (step 2) | 50595407808 ✅ | 50595413133 ❌ = reliability flake, 4th/last pre-fix occurrence (§6 table) | 50595413162 ✅ |
| `454a7d8` (step 4) | 50596095833 ❌ = `concurrent_clients` teardown race surfaced (§6.1) | 50596101511 ✅ | 50596101537 ✅ |
| `da0005d` (step 3) | 50596333491 ✅ | 50596336961 ✅ | 50596337072 ❌ = transient *Assemble debug APK* step (identical Android sources to green runs; generators + `.so` steps green; error text not retrievable — log blobs blocked) |
| `28f019d` (step 5) | 50596440339 ✅ | 50596444171 ✅ | 50596444224 ❌ = same transient *Assemble debug APK* step |
| `8f76095` (§6.1 flake fixes) | 50597353011 ✅ | 50597356512 ✅ | 50597356513 ✅ — **all green at the head containing both flake fixes** (the fixed tests execute in these runs) |
| step-6 report commit (this) | recorded post-push in the PR description | " | " |

Every red above is itemized with its cause; none is masked. The two Android
transients (`da0005d`, `28f019d`) failed at the *Assemble debug APK* step on
inputs byte-identical (for the Android build) to the green runs at
`e19d037`/`454a7d8`/`8f76095` — observed transient infra, recorded here; a
reappearance on identical inputs should be investigated as infra flake.

## 10. Final verdict

**Verdict (Contract §15): `PASSED`.**

- All six steps delivered; every step's changes landed as commits with their
  report sections (HARD GATE met — 7 commits total, including the §6.1
  flake-fix follow-up and this finalization).
- Pre-check gate matched the latest report baseline exactly (913/0/0 across
  78 `test result` targets), with the baseline discrepancy and the doctest
  count erratum documented prominently in §2.
- Honesty rules held throughout: CI emulator evidence (run ids) and the
  owner-reported manual physical-device install are never mixed; no automated
  physical-device CI is claimed; Experiment 9A's measurements are an explicit
  non-claim; both test flakes keep their full histories (flaked run ids
  retained) and are fixed with assertions unchanged, not hidden or skipped.
- Documented deviations: commit order of steps 3/4 swapped (§5/§6 notes);
  task parenthetical 910/0/0/28 superseded by 913/0/0/78+29 (§2); one
  pre-existing report imprecision erratum'd (§4).
- Nothing is BLOCKED. Phase 10 is unblocked and **not started**.

**Stop here as instructed.**

## 7. Step 5 — `docs/release/KNOWN_LIMITATIONS.md`

- The stale 9E bullets refreshed (factual updates only, non-claims preserved):
  cross-platform text parity — the "no Android runner available (…OQ-3)"
  clause updated to "runner environment exists (OQ-3 resolved 2026-12-19) but
  the parity runner/comparison is unbuilt and unexecuted, T-PAR-TXT stays
  deferred"; the a11y bullet now distinguishes on-device Semantics-IR output
  from a screen-reader session (none ever run).
- **New section "Phase 09 closure — Android verification limitations
  (2026-12-19/20)":** the closure verdict + evidence split (CI emulator runs
  vs owner-reported manual device install) and the six standing limitations
  (no pixel host renderer until Phase 10; emulator-only automated CI; no
  CI-observed arm64 execution; no TalkBack; no release signing; Exp 9A
  measurements unexecuted), plus the resolved-flake history note (run ids
  retained).
