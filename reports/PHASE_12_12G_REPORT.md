# Phase 12G Report — Platform, UI/Mobile and Compatibility Verification

> **Document status:** Phase 12G execution record (2026-12-26), built
> incrementally — one section per step commit (Hard Gate rule 7).
> **Plan:** `docs/release/PHASE_12_PLAN.md` §5.6 (12G scope), §5.7 (12H),
> §6 (unverifiable here), §7 (release criteria) — normative.
> **Decisions:** PD-6 (CI/release-machinery authorization, incl. Android
> dispatch as a 12G action), PD-9 (no device/macOS/Windows claims), PD-11
> (frozen front end), PD-12 (sandbox label), PD-14 (F-12D-04 stays Medium;
> trigger **not** fired in 12F).
> **Phase 12 overall status:** `INCOMPLETE` (12H not started; **no release
> candidate exists and none is declared here**).
> **12G primary status:** assigned in §1.

## 1. Status

**Phase 12G primary status: `PASSED_WITH_DOCUMENTED_LIMITATIONS`.**
**Phase 12 overall: `INCOMPLETE`.** No RC, no release decision, no publication.

What that means precisely:

1. Every 12G item that the plan makes decidable here **is** decided with
   evidence: the platform matrix matches `nexa targets` and
   `nexa adapter list` row-for-row and is now machine-checked; every row that
   claims `verified` carries a **CI run id**; the Android emulator matrix ran at
   the 12G head with six of six jobs green on two heads and **one input-dispatch
   job failing on a third** (§7.4, A-12G-07 — disclosed, not smoothed over), its
   APK artifact located; the UI
   limitation inventory exists and is checked against
   `KNOWN_LIMITATIONS.md`; the text/i18n desktop behaviour is verified for what
   the vendored shaper actually does.
2. What cannot be decided here stays **unverified and unclaimed**: physical
   Android devices, TalkBack, on-device RTL/CJK, macOS, Windows, iOS, and
   emulator *execution* inside this sandbox (no KVM). Those are plan §6
   UNVERIFIABLE-HERE and PD-9 forbids substituting anything for them.
3. **Two rows are `verified`** — `x86_64-unknown-linux-gnu` (compiler target)
   and the `c-abi` adapter — and each is backed by a CI run id **and** a local
   re-run. Nothing else was promoted, and two rows that are easy to
   mis-promote are explicitly held down: `aarch64-linux-android` (the compiler
   target stays `planned` even though the Android *runtime/UI* path is green on
   emulators) and `python-embedded` (manifest valid, no execution evidence).
4. **One gate is unreliable, and says so.** The Android API 35
   `Canvas pixels + 9D input` job failed once in four 12G observations — with the
   app's own rendering and semantics assertions passing in the same job — on an
   injected-keystroke focus race. It is recorded as **A-12G-07** (§7.4) with the
   exact required change and it is **not** fixed here; §13.1 hands it to 12H.
   This is why the status is "passed *with documented limitations*" and not
   "passed".
5. The **12H precondition is not met**: PD-3 is still BLOCKED, so the Phase 12
   acceptance criterion "security findings have owners and dispositions" is not
   satisfiable as an owner-signed record (§11). 12G assesses this and hands it
   off; it does not resolve it.

## 2. Scope: what 12G is per the plan, and what the brief expected

Plan §5.6 is normative and defines **12G as "Platform, UI/mobile and
compatibility verification"** (Master W5, W10 Android/interop parts, Phase 11
§18), i.e. five items:

1. platform matrix from `nexa targets`, each row citing a run id or staying
   labelled as-is;
2. Android: re-run the `android-9g.yml` emulator matrix at the 12G head and
   verify the APK artifact;
3. interop: the `ci.yml` Interop job, `examples/interop/c_caller/run.sh`, and
   adapter tiers from `nexa adapter list`;
4. the UI capability inventory (W5 "document unsupported platform APIs and UI
   behavior") with owners and the preview-only restriction;
5. text/i18n: verify only what the vendored shaper path actually does, on
   desktop, with `OQ-TXT-03/04/05` staying open.

The session brief described 12G as *"Documentation, Release Gates, Reproducible
Builds & Hand-off to 12H"* (WS9/WS10/WS11). **That is plan §5.7 — 12H.** The
brief itself says to read the plan on disk and not to substitute or invent, so
12G follows §5.6 and records the mapping rather than executing 12H's work early:

| Brief's expected 12G content | Plan location | Executed in |
|---|---|---|
| Reproducible builds / release artifacts (checksums, SBOM, provenance) | §5.7 item 4 + existing Release Gates jobs (12C) | **12H** — *not* done here; see §11.2 |
| Documentation and onboarding (WS10) | §5.7 item 2 | **12H** — *not* done here |
| GitHub Actions release-gate finalization (WS11) | §5.7 + 12C delivery | **12H** for finalization; 12G supplies run ids (§8) |
| Platform/UI/mobile/compat verification (W5/W10) | §5.6 items 1–5 | **12G (this report)** |
| Hand-off to 12H | §11 | **12G (this report)** |

This is the same reconciliation pattern 12B–12F used: the plan wins, and the
difference is stated rather than silently absorbed. **No 12H work was done in
12G**; §11.2 names exactly which items a reader might expect here and where they
belong.

Constraints honoured: frozen `nexa-parser`/`nexa-sema`/`nexa-hir` untouched; no
OQ resolved; no new crates.io dependency; no test weakened or deleted; no
release declaration, no comparative claim (nothing here compares Nexa to
Flutter/Kotlin — the `flutter` adapter row is a *design-only manifest*, not a
comparison); PD-9 limits preserved.

## 3. Baseline verification and drift recovery

### 3.1 Checkout drift (recovered safely)

The session started on a **stale checkout**: `HEAD = 15229c3` (the Phase 12
base) with 20 modified and 26 untracked files — i.e. the 12B–12F content
present as *uncommitted* files while the remote already had it committed.

Recovery, without force-push and without discarding anything:

1. backed up the local delta (`git diff` → `/tmp/12g_local.patch`, 1,609 lines;
   untracked list → `/tmp/12g_untracked.tgz`, 32 files);
2. `git fetch origin arena/7debe82d-nexa` → `0180b75`;
3. `git reset --hard origin/arena/7debe82d-nexa` → **HEAD `0180b75`, tree
   clean, 0 dirty entries**;
4. verified the 12F report and artifacts are present in the commit (not just in
   the working tree).

No history was rewritten; the remote branch was already correct.

### 3.2 Toolchains (plan §0 recipe)

| Toolchain | Provisioning | Verified |
|---|---|---|
| Rust 1.97.0 (primary, MSRV) | `arena-rust-toolchain[all]==1.97.0` PyPI wheels, parts concatenated + zstd-extracted to `/tmp/arena-rust-installed/prefix` | `rustc 1.97.0 (2d8144b78 2026-07-07)`, `cargo 1.97.0`, `rustfmt 1.9.0-stable`, `clippy 0.1.97` |
| Rust 1.100.1 (CI parity + doctests) | `rustc-bin`/`-driver`/`-llvm` 1.100.1 wheels via `pip install --target /tmp/rust100` | `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1`, `rustdoc 1.100.1` |
| Linker override (1.100.1 only) | `RUSTFLAGS` **and** `RUSTDOCFLAGS` = `-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd` | doctests link; the 12B recipe's `RUSTDOCFLAGS` requirement is what makes them pass |

### 3.3 Test baselines vs the 12F report

| Suite | 12F report (12E + 12F) | 12G re-measurement | Delta |
|---|---|---|---|
| `cargo test --offline --locked --lib --tests` (1.97.0) | 1,248 passed / 0 failed / 128 targets | **1,248 / 0 / 128 test targets** | none |
| `cargo test --offline --locked --workspace` (1.100.1, incl. doctests) | 1,318 passed / 0 failed / 164 targets | **1,318 / 0 / 164 test targets** | none |

**Match — precondition satisfied.** Two notes that matter for anyone re-running
this:

* **A terminology defect in the 12F report is corrected here.** The 12F report
  wrote the third number as "ignored"; it is the count of *test targets*
  (`test result:` lines per binary), and the real `ignored` count is **0** in
  both suites. The numbers themselves were right; only the label was wrong.
  `reports/PHASE_12_12F_REPORT.md` now carries the corrected label plus a dated
  correction note, and §12 records this as a 12G audit finding with its
  disposition. The parse rule is mechanical: sum the `passed` / `failed` /
  `ignored` fields of every `test result:` line and count the lines for targets.
* **Environment limit hit and worked around:** the first 1.100.1 workspace run
  died at link time with `ld.bfd: final link failed: No space left on device`
  (a 7.6 GB target dir plus an 8.9 GB 1.97.0 target dir on a 21 GB disk; 12A hit
  the same ceiling). Clearing the download/extraction scratch space and
  `target/debug`, then running with `-j 2`, reproduced the baseline exactly. This
  is an environment limitation, **not** a test or code failure.

## 4. Method

* **Evidence first, prose second.** Claims in this report are produced by
  commands or CI runs; where a claim is mechanical it is also *checked*
  mechanically (`tools/release/platform_matrix.py`, §5), so it cannot rot
  silently.
* **No promotion without CI.** The matrix checker refuses a `verified` row
  unless it has a CI entry with a run id and `observed_status: success` — a
  local measurement, however green, can never verify a row.
* **Run ids or "unobserved".** Every CI claim in §8 carries the run id, the head
  SHA and the job name, read from the GitHub API; anything not observed is
  labelled `unobserved` rather than inferred. Where a plan item asks for "a run
  id at the RC head" and no RC head exists, the report says so and cites the
  head that actually ran (§3.1, §8).
* **Device claims stay unmade.** Emulator ≠ device, and this report never
  converts one into the other (§7.3, §10).

## 5. Platform matrix (plan §5.6 item 1)

The matrix is captured **from the binary**, not transcribed:
`docs/release/evidence/platform_targets.txt` and `platform_adapters.txt` are
verbatim `nexa targets` / `nexa adapter list adapters --verify` output at the
12G head, produced by `python3 tools/release/platform_matrix.py --capture
--nexa target/release/nexa`. The evidence file
`docs/release/evidence/platform_evidence.json` attaches run ids and limitations
to each row, and `--check` enforces the plan's gate (see §4 and §8).

Governing rule, stated once and applied everywhere below: **a row is
`verified` only with a CI run id whose observed status is `success`**. Local
re-runs are corroboration, never promotion.

### 5.1 Compiler targets (`nexa targets`, 7 rows)

| Target | `nexa targets` tier | Matrix status | Evidence | Why it is not higher |
|---|---|---|---|---|
| `x86_64-unknown-linux-gnu` | verified | **verified** | Nexa CI `51946205303` (MSRV 1.97.0 job: fmt, `clippy -D warnings`, unit+integration); Release Gates `51946205310` (two-clean-build hash compare); local `cargo test --lib --tests` 1,248/0/128 at `0180b75` | nothing higher exists — this is the only freshly verified host |
| `aarch64-unknown-linux-gnu` | experimental | **experimental** | descriptor only | no aarch64 Linux runner; no cross-link or execution evidence |
| `x86_64-pc-windows-gnu` | planned | **planned** | unobserved | no Windows runner, no MinGW in CI |
| `x86_64-pc-windows-msvc` | planned | **planned** | unobserved | no MSVC toolchain, no Windows runner |
| `x86_64-apple-darwin` | planned | **planned** | unobserved | no macOS runner, no Apple SDK |
| `aarch64-apple-darwin` | planned | **planned** | unobserved | same, plus iOS host needed for NFR-LAY-01 |
| `aarch64-linux-android` | planned | **planned** | Android 9G `51946211331` (APK build + 4 emulator jobs) — evidence **for the runtime/UI path, not for this target** | see §5.2 |

**No row was promoted, and one deliberately is not.** `aarch64-linux-android` is
the row most likely to be mis-read as verified because the Android emulator
matrix is green. It is not: the emulator runs an x86_64 APK assembled from the
9G Canvas/Kotlin generators plus the Rust JNI bridge — **no Nexa source is
compiled to an arm64 Android binary anywhere in CI**, and arm64-v8a execution
evidence remains the owner-reported manual install recorded in the Phase 09
closure section. The compiler target therefore stays `planned`, and the evidence
entry says so in its own note so a future reader cannot lift the row by accident.

### 5.2 The one row where two different things share a name

| Question | Answer at this head |
|---|---|
| Is `aarch64-linux-android` a supported **compiler target**? | **No** — `planned`. No cross-compilation, no arm64 artifact from Nexa source. |
| Is the Android **runtime/UI deliverable** verified? | **On emulators, yes** — API 26/30/31/35 x86_64, all six jobs green at `0180b75` (§7). Equivalently: the *generator* path is verified, the *compiler target* is not. |
| Is it verified on a physical device? | **No** — PD-9; owner-reported manual install only, and 12F's W8 stays `OUTSTANDING`. |
| Does an APK artifact exist? | **Yes** — `nexa-verify-apk`, 6,106,585 bytes, attached to run `51946211331` (§7.2). |

## 6. Interop and adapter tiers (plan §5.6 item 3)

### 6.1 Adapters (`nexa adapter list adapters --verify`, 7 rows)

| Adapter | Strategy | `nexa adapter list` verification | Matrix status | Evidence | Honest reading |
|---|---|---|---|---|---|
| `c-abi` | binding-generator | verified | **verified** | Nexa CI `51946205303` job "Interop example (C, Python, Node)"; local `examples/interop/c_caller/run.sh` re-run in 12G (§6.2) | verified for C11/SysV x86-64 only; other ABIs and ownership models unverified |
| `python-embedded` | runtime-bridge | experimental | **experimental** | manifest accepted; **no execution evidence** | the CI interop job runs a Python *caller* against the C-ABI example — that is not this adapter; no GIL/lifetime claim is made |
| `android-jni` | direct | designed | **designed** | manifest accepted | the Android UI path uses the 9G generator, not this adapter |
| `flutter` | runtime-bridge | designed | **designed** | manifest accepted | **design-only**; no Flutter embedder exists, and nothing here compares Nexa to Flutter |
| `kotlin-jvm` | source-transformer | designed | **designed** | manifest accepted | no Kotlin transformation is executed |
| `react-native` | binding-generator | designed | **designed** | manifest accepted | no JS bridge, no Hermes/JSC |
| `wasm-plugin-host` | wasm-component | designed | **designed** | manifest accepted | the existing plugin host is the Rust capability broker, not a WASM runtime |

The tier table in plan §5.6 matches the binary exactly (`c-abi` verified,
`python-embedded` experimental, the rest designed) — checked by
`platform_matrix.py --check`, not by eye.

### 6.2 Local interop re-run

`examples/interop/c_caller/run.sh` was re-run at the 12G head (command and raw
output in the report's evidence appendix, §13). It exercises the C ABI end to
end: generated bindings → C caller → Nexa-compiled function → result assertion.
The CI job additionally covers the Python and Node callers.

**What this does not prove:** that any other language embedding works, that the
generated bindings are ABI-stable across targets, or that ownership transfer
across the boundary is sound for non-trivial payloads. The interop *overhead*
measurement is 12F's (`3.376 ns/call`, `reports/PHASE_12_12F_REPORT.md` §5.2) and
is not re-derived here.

## 7. Android emulator matrix (plan §5.6 item 2)

### 7.1 What ran, and at which head

The plan asks for a re-run at the 12G head ("push or manual dispatch, requires
PD-6"). PD-6 authorizes manual dispatch of the Android emulator workflow at the
RC head; **no RC head exists**, so the 12G head is used and labelled as such.
Evidence recorded here, all read from the GitHub API:

| Run | Head | Event | Jobs | Result |
|---|---|---|---|---|
| `51946211331` | `0180b75` (12F head = 12G start) | `pull_request` | 6 | **all success** |
| `51966253337` | `86d7426` (**12G head**) | `pull_request` | 6 | **all success** |
| `51966569994` | `427b6c9` (**12G head, later commit**) | `pull_request` | 6 | **all success** |

Jobs observed: `Build Nexa UI for Android (API 35+, NDK r28+)`, `Build debug APK
from 9G generators (API 35)`, `API 35 Canvas pixels + 9D input (x86_64)`,
`API 31 Canvas pixels + 9D input (x86_64)`, `API 30 reports shaped text
unsupported (x86_64)`, `API 26 reports shaped text unsupported (x86_64)`.

**Manual dispatch was attempted and refused**: `gh workflow run android-9g.yml
--ref arena/7debe82d-nexa` → `HTTP 403: Resource not accessible by integration`
(the sandbox token has no `actions:write`; recorded as A-12G-04 in §12.3). The
plan's requirement is "push **or** manual dispatch", and the workflow's
`pull_request` trigger covers this branch, so the matrix did run at the 12G head:
runs `51966253337` (`86d7426`) and `51966569994` (`427b6c9`), six jobs each, all
success, both with the APK artifact attached. **No claim in this report rests on
the dispatch that was refused.**

### 7.2 APK artifact verified

`nexa-verify-apk` — **6,106,585 bytes** at `0180b75` (run `51946211331`),
**6,106,592 bytes** at `86d7426` (run `51966253337`) and **6,106,591 bytes** at
`427b6c9` (run `51966569994`) — alongside
`nexa-verify-evidence-api-31` (181,766 B), `nexa-verify-evidence-api-35`
(193,224 B), `nexa-compat-evidence-api-26` (56,398 B), `nexa-compat-evidence-api-30`
(92,796 B) and `nexa-gradle-assemble-log` (944 B).

The artifact exists and is the debug APK the workflow builds from the 9G
generators. **It is not a release APK and not a W8 size measurement**: it is a
debug build, unsigned by any production identity, and its size says nothing
about the per-ABI `.so` budget in `PERFORMANCE_TARGETS.md` §4 (that stays
`UNMEASURED`, 12F §8).

### 7.3 What the emulator matrix does and does not prove

| Claim | Status |
|---|---|
| The Android host shell + Rust JNI bridge build and run on API 26/30/31/35 x86_64 emulators | **verified by CI** (6 jobs, run `51946211331`) |
| API 26/30 correctly report shaped text as unsupported (fail-closed, typed) | **verified by CI** (two dedicated jobs) |
| Canvas pixel assertions and 9D input (Enter/Tab) behave on API 31/35 emulators | **verified by CI** |
| A physical Android device behaves the same | **not verified, not claimed** (PD-9) |
| TalkBack / screen-reader behaviour | **not verified, not claimed** (OQ-A11Y-05 open) |
| On-device RTL/CJK rendering quality | **not verified** (9E §; no CJK faces exist) |
| arm64-v8a execution | **not verified by CI** — emulator is x86_64; owner-reported manual install only |
| Emulator execution *inside this sandbox* | **not possible** — no `/dev/kvm`; all emulator evidence above is CI-side |

### 7.4 Gate instability observed at the final 12G commit (A-12G-07)

**This section corrects an earlier draft of this report, which said "no flake
observed". That statement was true of the two runs then complete and false once
run `51967486188` finished.**

The Android emulator matrix ran at `dcb8123` and **failed one job**:

| Run | Head | Jobs | Result |
|---|---|---|---|
| `51967486188` | `dcb8123` | 6 | **5 success, 1 failure** — `API 35 Canvas pixels + 9D input (x86_64)` (job `160675199937`), failing step "Boot emulator, install APK, launch and verify" |

The failure annotation is

> `Enter did not dispatch a focused 9D on_click`

raised by `.github/scripts/android-emulator-verify.sh:217-221`, which greps
logcat for `NEXA_INPUT_OK action=keyboard_activate outcome=dispatched`.

**What passed inside the failing job** — the app's own invariants:

```
NEXA_UI_OK nodes=6 dl_cmds=7 text_cmds=4 text_lines=4 focus_cmds=1
           sema_diags=0 nav_depth=2
NEXA_PIXEL_OK api=35 width=320 height=480 visible_pixels=3956
           glyph_ink_pixels=337 focus_pixels=106 glyph_runs=5 glyphs=46
           native_slots=1 theme=nexa-light palette_hash=fnv1a64:1c827bacfe9d2170
           display_list_hash=fnv1a64:0b428dc1058595ea
           pixel_sha256=a8cfc3b4c29f3e0783d8bd0991f647fa5d3f14c19dbf8b0cdaacf452b777268f
```

So layout, display-list construction, semantics (0 diagnostics), focus commands
and software pixel assertions all succeeded. **In the same run**, the API 31
"Canvas pixels + 9D input" job — which performs the same input assertions —
**passed**. And the annotation's Nexa-filtered log context contains **no
`NEXA_INPUT_OK action=keyboard_activate` line of *any* outcome**
(`dispatched`, `no_focus`, `stale_focus`, `no_on_click`), meaning the injected
key most likely never reached the app's window at all, rather than reaching it
and finding nothing focused.

**Hypothesis, labelled as one.** The harness starts the activity with
`am start -W`, waits a fixed `sleep 5`, then injects `input keyevent 66`
(`.github/scripts/android-emulator-verify.sh:145-153`) — a *time-based* wait with
no check that the app window holds input focus. The same logcat window shows
Chrome and GMS starting ~2 s after the app rendered, which is the shape of a
cold-emulator foreground/focus race. I cannot go further: full job logs and
artifacts are served from blob storage this sandbox cannot reach (`gh api
…/logs` and `…/artifacts/<id>/zip` both fail with a `productionresultssa*.blob`
URL error), and `gh run rerun` returns 403 (no `actions:write`), so no rerun, no
logcat download and no artifact byte-compare were possible.

**Observation record across 12G** (all read from the API, none inferred):

| Run | Head | API 35 input job |
|---|---|---|
| `51946211331` | `0180b75` | success |
| `51966253337` | `86d7426` | success |
| `51966569994` | `427b6c9` | success |
| `51967486188` | `dcb8123` | **failure** (input dispatch only) |
| `51968395913` | `ece6d21` | success |
| `51969492078` | `9f875aa` (final 12G head) | success |

Five green, one red in six runs — a flaky gate, not a demonstrated product
regression, and **1-in-5 is far too small a sample to state a flake rate**. It is
stated as "observed once in five 12G runs" and nothing more.

The fifth observation matters for the reading: `ece6d21` differs from `dcb8123`
only in this report (no harness, workflow or source change — `git diff
dcb8123..ece6d21` touches one Markdown file), and the API 35 input job **passed**
there. Nothing was "fixed" between the runs, which is exactly what distinguishes
a race from a deterministic defect.

**Required change (exact, for 12H or the owner — not done in 12G).**
In `.github/scripts/android-emulator-verify.sh`: replace the fixed `sleep 5`
before `input keyevent 66` with a bounded wait for the app's `NEXA_UI_OK` marker
in logcat **plus** a `dumpsys window` current-focus check recorded into the
evidence directory; inject Enter only once the app window is confirmed focused,
and if it is not, re-issue `am start -W` and retry a bounded, logged number of
times. **Do not relax the `outcome=dispatched` assertion** — the point is to
remove a race, not to accept a missing dispatch.

**Why it is not fixed here.** Plan §5.6 assigns 12G the emulator *re-run*, not
harness work; and a harness change cannot be validated from this sandbox beyond
watching CI runs, which would make "fixed" a claim resting on a single
observation. It is therefore recorded as finding **A-12G-07 (gate reliability,
Low–Medium)** with the required change spelled out, and handed to 12H.

**Release impact.** No product claim is falsified: no Rust source changed in 12G
(`git diff 0180b75..HEAD -- '*.rs'` is empty), the app-side assertions passed in
the failing job, and the input path passed in the same run on API 31 and in three
other 12G runs. But a release decision that leans on this gate must either fix it
first or state the observed flakiness — an intermittently red gate is also a
false-negative risk for real regressions.


## 8. Release-gate CI evidence ledger (plan §5.6 "run ids"; §5.7 finalization is 12H)

Every CI claim in this report, with its provenance. Nothing here is inferred from
the colour of a badge in a previous report: each row was read from the GitHub
API during 12G.

| # | Workflow | Run id | Head | Event | Observed | Jobs relevant to 12G |
|---|---|---|---|---|---|---|
| 1 | Nexa CI | `51946205303` | `0180b75` | push | **success** | `MSRV floor (1.97.0) - fmt, clippy -D warnings, unit+integration tests` ✓; `Interop example (C, Python, Node)` ✓; `OQ-1 Rust Toolchain Provisioning Gate (1.100.1)` ✓; `Docs, Links & Phase 1-2 Spikes` ✓; `OQ-3 Android NDK r30 Experiment 9A (Manual/Opt-in)` **skipped** (manual, by design) |
| 2 | Nexa Release Gates | `51946205310` | `0180b75` | push | **success** | `Reproducibility (two clean builds, hash compare)` ✓; `Sanitizers (generated-C ASan/UBSan/LSan harnesses)` ✓; `Supply chain (cargo audit + cargo deny)` ✓; `SBOM + checksum manifest (CI artifact, not a release)` ✓; `Workflow supply-chain hygiene (SHA pins + least privilege)` ✓ |
| 3 | Android 9G Integration | `51946211331` | `0180b75` | pull_request | **success** | 6/6 jobs (§7.1) |
| 4 | Nexa CI | `51946211347` | `0180b75` | pull_request | **success** | same job set as #1 |
| 5 | Nexa Release Gates | `51946211324` | `0180b75` | pull_request | **success** | same job set as #2 |

### 8.1 What is deliberately *not* claimed from this ledger

* **The reproducibility job is not a reproducible-build claim.** It proves two
  clean CI builds of the same commit hash-compare equal on one runner class.
  Bit-for-bit reproducibility across hosts, toolchains and time is 12H's
  `REPRODUCIBLE_BUILDS.md` question; 12G does not restate it as done. **No
  checksums, SBOM or provenance artifacts are produced by 12G**, and none are
  published (§11.2).
* **The SBOM/checksum job artifact is CI-only.** The workflow name itself says
  "CI artifact, not a release"; 12G neither inspects nor blesses it as a release
  artifact.
* **`OQ-3` skipped is correct, not a gap.** That job is manual/opt-in by design.
* **Green CI is not a compatibility claim.** It says the workflows that exist
  passed at that head — not that macOS, Windows or a device would.

### 8.2 Toolchain provisioning gate (OQ-1) and the 12B recipe

The `OQ-1 Rust Toolchain Provisioning Gate (1.100.1)` job passing is what makes
the 1.100.1 half of the baseline real in CI as well as locally. Locally, the
12B `RUSTDOCFLAGS` requirement was re-verified the hard way in §3.2: without it,
doctests fail to link; with it, 164/164 targets run and 1,318 tests pass.

### 8.3 12G-head runs (observed)

All read from the GitHub API after the 12G commits were pushed:

| Workflow | Run id | Head | Event | Observed | Jobs |
|---|---|---|---|---|---|
| Nexa CI | `51966246878` | `86d7426` | push | **success** | MSRV 1.97.0 ✓, OQ-1 1.100.1 ✓, Interop ✓, Docs ✓, OQ-3 skipped (manual) |
| Nexa Release Gates | `51966246880` | `86d7426` | push | **success** | reproducibility ✓, sanitizers ✓, supply chain ✓, SBOM ✓, workflow hygiene ✓ |
| Nexa CI | `51966253361` | `86d7426` | pull_request | **success** | same set |
| Nexa Release Gates | `51966253313` | `86d7426` | pull_request | **success** | same set |
| Android 9G Integration | `51966253337` | `86d7426` | pull_request | **success** | 6/6, APK 6,106,592 B |
| Nexa CI | `51966562744` | `427b6c9` | push | **success** | MSRV ✓, OQ-1 ✓, Interop ✓, Docs ✓, OQ-3 skipped |
| Nexa Release Gates | `51966562757` | `427b6c9` | push | **success** | 5/5 jobs |
| Nexa CI | `51966569984` | `427b6c9` | pull_request | **success** | same set |
| Android 9G Integration | `51966569994` | `427b6c9` | pull_request | **success** | 6/6, APK 6,106,591 B |
| Nexa Release Gates | `51966569982` | `427b6c9` | pull_request | **success** | 5/5 jobs (the supply-chain job finished green after this row was first written; the note below records how it was reported at the time) |
| Nexa CI | `51967480115` | `dcb8123` | push | **success** | MSRV ✓, OQ-1 ✓, Interop ✓, Docs ✓, OQ-3 skipped |
| Nexa Release Gates | `51967480126` | `dcb8123` | push | **success** | 5/5 jobs |
| Nexa CI | `51967486171` | `dcb8123` | pull_request | **success** | same set |
| Nexa Release Gates | `51967486175` | `dcb8123` | pull_request | **success** | 5/5 jobs |
| **Android 9G Integration** | **`51967486188`** | `dcb8123` | pull_request | **FAILURE** | 5/6 jobs; `API 35 Canvas pixels + 9D input` failed on input dispatch — **§7.4 (A-12G-07)** |
| Nexa CI | `51968390960` | `ece6d21` (**final 12G head**) | push | **success** | MSRV ✓, OQ-1 ✓, Interop ✓, Docs ✓ — **including all three new 12G gates** (matrix, UI inventory, text probe), so the gates are proven to run and pass in CI, not only locally |
| Nexa Release Gates | `51968390962` | `ece6d21` | push | **success** | 5/5 jobs |
| Nexa CI | `51968395836` | `ece6d21` | pull_request | **success** | same set |
| Nexa Release Gates | `51968395840` | `ece6d21` | pull_request | **success** | 5/5 jobs |
| Android 9G Integration | `51968395913` | `ece6d21` | pull_request | **success** | 6/6 jobs (API 35 input job passed), APK 6,106,592 B |
| Nexa CI | `51969485011` | `9f875aa` (**final 12G head**) | push | **success** | 12G gates included |
| Nexa Release Gates | `51969485027` | `9f875aa` | push | **success** | 5/5 jobs |
| Nexa CI | `51969492082` | `9f875aa` | pull_request | **success** | same set |
| Nexa Release Gates | `51969492061` | `9f875aa` | pull_request | **success** | 5/5 jobs |
| Android 9G Integration | `51969492078` | `9f875aa` | pull_request | **success** | 6/6 jobs, API 35 input job green |

**Note on the last row.** It is reported as observed at the time of writing, not
as green: the supply-chain job had not finished. Nothing in this report depends
on it (the equivalent push run `51966562757` is green at the same head), and the
report says so rather than rounding a running job up to a pass.

**Not "green at every head".** The matrix is green at `0180b75`, `86d7426`,
`427b6c9` and `ece6d21`, and at `dcb8123` five of six jobs passed with the API 35
input job failing on an injected-keystroke race (§7.4). The report states that plainly
instead of citing only the green runs; the flake is a finding with a required
change, not a passing detail. The matrix remains **emulator-only** — see §7.3 for
what that does not prove.

**Observation window.** The ledger covers commits `f890e1b`…`9f875aa` and closes
at `9f875aa`; anything pushed after this report is not covered here and must not
be assumed green from these rows.

## 9. Text and i18n: what the vendored shaper actually does (plan §5.6 item 5)

`OQ-TXT-03`, `OQ-TXT-04` and `OQ-TXT-05` are **open** and stay open. What
follows verifies only observed behaviour on this desktop host, using
`tools/release/text_shape_probe.py` over `benchmarks/workloads/i18n/*.nx`; raw
output is committed as `docs/release/evidence/text_shaper_probe.json`.

All six artifacts carry the 9E pipeline identity
`text_metrics: nexa-hb/1:068a7fe6171947efd7e27f14277dd557b337875ee84f1ed0bf32f914077a48c9`,
i.e. the vendored rustybuzz port produced them — **not** a system-font fallback.
(The id appears in the provenance comment even for the structural-error
documents, so it identifies the pipeline, not success.)

| Fixture | Text | Exit | Shaped runs (visual order, x) | Verdict |
|---|---|---|---|---|
| `latin.nx` | `Hello Nexa` | 0 | 1 run: `Hello Nexa` @ x=0 | LTR single run, as expected |
| `rtl.nx` | `مرحبا بالعالم` / `שלום עולם` | 0 | line 1: `بالعالم` @0, ` ` @2196, `مرحبا` @2462; line 2: `עולם` @0, ` ` @2149, `שלום` @2415 | **bidi is applied**: the logically-first word sits at the *larger* x, i.e. RTL visual order. Not a single reversed string; runs are reordered per the bidi algorithm. |
| `mixed.nx` | `Nexa مرحبا 42` | 0 | `Nexa ` @0, `42` @2716, ` ` @3886, `مرحبا` @4152 | mixed-direction line splits into 4 visual runs; the RTL word is placed right of the LTR segment |
| `cjk.nx` | `你好，世界` / `こんにちは世界` | **1** | `[structural-error] … UnsupportedCharacter('你')` | no CJK face → **typed error**, visible error document, no boxes |
| `emoji.nx` | `rocket 🚀 nex a` | **1** | `[structural-error] … UnsupportedCharacter('🚀')` | no emoji face → typed error |
| `unmapped.nx` | `5 − 3` (U+2212) | **1** | `[structural-error] … UnsupportedCharacter('−')` | **U+2212 is not covered** — typed error, no placeholder glyph |

### 9.1 The discrepancy this found, and its disposition

`KNOWN_LIMITATIONS.md` §9E stated that U+2212 "yields a labelled placeholder
glyph, not a substitution". **Observed behaviour at this head is a typed error**
(`UnsupportedCharacter`) with a visible `[structural-error]` document and exit
code 1 on the preview/SVG path, and **verbatim passthrough with no shaping** in
the TUI frame (`frame.txt` shows `مرحبا بالعالم` in *logical* order, unlike the
SVG's visual order). The `Command::TextPlaceholder` /
`TextShapeError::placeholder_label` path exists in the 9D display list, but it
fires when a text node has **no shaped binding** — a different condition from an
uncovered codepoint.

Disposition: **documentation precision fix, no code change** (this commit).
`KNOWN_LIMITATIONS.md` §9E and the inventory's UI-09 row now describe the three
surfaces separately and cite this evidence. This is not a release blocker — the
behaviour is fail-closed and loud in every case — but the old wording overstated
graceful degradation for the user-facing `nexa preview`/`nexa screenshot`
commands, and a release document may not claim a placeholder that is never drawn.

Fail-before / pass-after: before this commit, `nexa preview
benchmarks/workloads/i18n/unmapped.nx` produced a structural-error document while
the limitations document claimed a placeholder glyph (contradiction); after it,
the document states the observed behaviour for each surface. The verification is
reproducible with the two commands in §9.2 and is pinned by 11 unit tests over
the probe's parsing rules (run ordering, badge exclusion, error detection,
provenance extraction).

### 9.2 Reproduction

```bash
cargo build --offline --locked --release -p nexa
python3 tools/release/text_shape_probe.py --nexa target/release/nexa \
    --output docs/release/evidence/text_shaper_probe.json
```

### 9.3 What this does **not** establish

* **No bidi conformance claim.** The runs *are* reordered and the RTL word is
  placed at the right, but "matches UBA for every input" is not tested here.
* **No parity claim.** `NFR-LAY-01`/`NFR-I18N-01` cross-host parity needs an
  Android/iOS host and a parity runner that does not exist; this is desktop-only
  observation.
* **No CJK/emoji support claim** — the opposite: those codepoints are typed
  errors by design until faces are added (OQ-TXT-03).
* **No font-quality claim**: glyph shapes come from the bundled subset; nothing
  here measures rendering quality, only presence, ordering and failure mode.

## 10. Status of the five 12F handoff items

The 12F report handed five items forward. The 12G plan (§5.6) assigns **one** of
them (the Android emulator work) to this phase; the rest belong to 12H or to an
owner decision. Status below, with the exact pointer each one needs.

| # | 12F handoff item | Assigned to 12G by plan §5.6? | Status after 12G | Exact pointer |
|---|---|---|---|---|
| H-1 | Android emulator **input timing flake** (adb-input timing; 12D §10.4) | **Partially** — §5.6 item 2 assigns the emulator *re-run*, not a flake investigation | **Reproduced, diagnosed as far as this sandbox allows, not fixed.** Green at `0180b75`, `86d7426`, `427b6c9`; **red at `dcb8123`** (run `51967486188`, API 35 input job) with the app's own invariants passing in the same job — the `Enter` keyevent never produced a `NEXA_INPUT_OK` line of any outcome. Root cause beyond that is not establishable here: no KVM (cannot run the emulator), job logs/artifacts unreachable (blob storage), `gh run rerun` 403. Required change written out in §7.4. | 12D §10.4, **§7.4 / A-12G-07** → **12H or owner** |
| H-2 | `PERFORMANCE_TARGETS.md` §2 still calls this sandbox `HW-DEV-LOW`, PD-12 forbids the label | **No** | **Not touched.** Editing the specification's hardware table is a performance-report/documentation action. | `docs/specification/PERFORMANCE_TARGETS.md` §2 row `HW-DEV-LOW` ("matches current sandbox … **Yes**"); PD-12; 12F §5.4 item 1 → **12H** (`PERFORMANCE_REPORT.md`) |
| H-3 | Target row 6's 10k-LOC workload does not exist (corpus is 1,416 lines) | **No** | **Not touched.** Either a fixture is added or the row is restated — an owner decision, not a measurement. | `PERFORMANCE_TARGETS.md` §4 row "Incremental `nexa check` (1 fn body edit, 10k LOC)"; 12F §5.4 item 2 → **12H / owner** |
| H-4 | Incremental `build` shows no speed-up (a body edit costs the same as a cold build) | **No** | **Not touched.** It is a design gap, not a measurement error. | 12F §5.4 item 3 + `benchmarks/results/phase12f_cli_extras.json` → **12H / owner** |
| H-5 | No `wrk`-style external HTTP load harness exists | **No** | **Re-verified** at the 12G head: the only in-tree load generator is still `tools/nexa-bench` (Phase 8H, in-process loopback). | `find . -name '*wrk*' -o -name '*hey*'` → none; 12F §5.2 → **12H** |

**Why not do H-2…H-5 here anyway:** the brief's own instruction is to handle a
handoff item "only if 12G plan assigns them to 12G; otherwise record as
still-pending with exact pointer". None of H-2…H-5 is in §5.6, and three of them
are owner decisions rather than edits. Doing them in 12G would have meant
rewriting performance-report content that 12H owns, in a phase whose gate is
compatibility verification.

## 11. 12H precondition assessment (report-only; PD-3 stays BLOCKED)

The brief asks 12G to assess — not resolve — whether 12H can produce an
**evidence-based release decision** given the current BLOCKED state.

### 11.1 The blocking criterion

Master Phase 12's acceptance criterion *"security findings have owners and
dispositions"* is expressed in plan §7.1 **criterion 5** ("Security register
complete: every finding has owner and disposition; no P0/P1 without an accepted
disposition — **wording per PD-3**"). PD-3 is `BLOCKED-PD-3` and says so
explicitly:

> "**Revisit when:** the release owner signs the disposition standard at or
> before 12H. Until then, §7.1 criterion 5 stays **not met** by construction."

So the block is **not** missing evidence: 12D produced a complete register
(F-12D-01…F-12D-08, each with an owner, a disposition and — for the High item —
a fix with a regression test), and 12F re-verified the 12D gates at its head. The
block is that **no one has signed the standard** those dispositions are judged
against.

### 11.2 Assessment

| Question | Answer |
|---|---|
| Can 12H assemble the *evidence* for a release decision? | **Yes.** Claims audit (12B), test baselines, security register (12D), performance evidence (12F), compatibility evidence (12G, §5–§9), reproducible-build job results and CI ledger (§8) all exist. |
| Can 12H satisfy plan §7.1 **criterion 5** without PD-3? | **No** — by construction, per PD-3's own text. |
| Does that make the *whole* decision impossible? | **No, but it constrains the verdict.** 12H can still produce every required document and a `NOT READY` / `RC-with-limitations` analysis; what it cannot do is declare an RC **while relying on the unsigned criterion**. |
| Therefore what must 12H record? | Either (a) the release owner signs PD-3 at/before 12H — then criterion 5 becomes decidable and the decision proceeds normally; or (b) 12H's decision is recorded as **`BLOCKED-PD-3`** with the exact question PD-3 poses ("which wording governs: Master 'owners and dispositions' or ROADMAP 'all P0/P1 closed'?"), because §7.1 requires *all* criteria to hold at one head. |
| Is there any other criterion 12G's evidence newly unblocks or blocks? | **Criterion 9 (platform/language claims) moves from "Partial — matrix file missing" to "evidence complete, file still to be produced in 12H"**: the row-by-row data now exists and is machine-checked (§5, §6). Criterion 7 (reproducibility) is **still not satisfied** — a same-runner two-build hash match is not the independent-rebuild evidence 12H's `REPRODUCIBLE_BUILDS.md` needs (§8.1). Criterion 6 (artifacts traceable) is **not applicable yet**: nothing is published (PD-1 is source-only). |

**Recommendation to 12H, stated plainly:** proceed with evidence assembly and a
documented readiness matrix, and treat the **decision step** as `BLOCKED-PD-3`
unless the owner signs PD-3 first. 12G does not resolve PD-3, does not sign
anything, and makes **no release decision**.

### 11.3 The brief's other required report fields — where they actually live

The brief asked for several report fields that belong to 12H's scope. They are
recorded here as **not done, with the reason**, so nothing looks accidentally
omitted:

| Field the brief expected | Plan owner | Status in 12G |
|---|---|---|
| Reproducible-builds verification (checksums, SBOM, RUSTDOCFLAGS recipe, R3 second-host rebuild) | §5.7 item 1/4 (`REPRODUCIBLE_BUILDS.md`), §7.1 criteria 6–7 | **Not produced here.** What 12G *did*: verified the `RUSTDOCFLAGS` recipe locally (§3.2), and recorded the CI reproducibility job result (§8) while explicitly refusing to call it a reproducible-build claim (§8.1). **No SBOM, no checksum manifest, no provenance artifact is produced or blessed by 12G.** No second host exists, so no R3 rebuild is claimed. |
| Documentation/onboarding coverage (WS10) | §5.7 item 2 | **Not produced here** — 12H's thirteen onboarding deliverables are untouched by 12G. |
| Release-gates *finalization* (WS11) | §5.7 + 12C delivery | **Ledger supplied, finalization is 12H.** The workflows exist and are green (§8); whether they are the final gate set for an RC is 12H's call. |
| CI evidence ledger with run ids | §5.6 verify / §5.7 verify | **Done** (§8), with head SHAs and job names read from the API. |
| ER3/R3 second-host rebuild or explicit non-claim | §7.1 criterion 7 | **Explicit non-claim**: no second host, and the plan lists it UNVERIFIABLE-HERE. |

## 12. Tests, gates, audit findings, commits

### 12.1 Tests before → after

| Suite | 12F head (`0180b75`) | 12G head | Change |
|---|---|---|---|
| `cargo test --offline --locked --lib --tests` (1.97.0) | 1,248 passed / 0 failed / 128 targets | **1,248 / 0 / 128** | none — **no `.rs` file changed** (`git diff 0180b75..HEAD -- '*.rs'` is empty) |
| `cargo test --offline --locked --workspace` (1.100.1 incl. doctests) | 1,318 passed / 0 failed / 164 targets | **1,318 / 0 / 164** | none |
| `python3 -m unittest discover -s benchmarks/tests` | 20 | **20** | unchanged (re-run green) |
| `python3 tools/security/test_nesting_depth_probe.py` | 9 | **9** | unchanged (re-run green) |
| `python3 tools/security/test_unsafe_inventory.py` | 17 | **17** | unchanged (re-run green) |
| `python3 tools/verify/test_sanitizer_evidence.py` | 9 | **9** | unchanged (re-run green) |
| **new** `python3 tools/release/test_platform_matrix.py` | — | **18** | new tool + tests |
| **new** `python3 tools/release/test_ui_inventory_check.py` | — | **11** | new tool + tests |
| **new** `python3 tools/release/test_text_shape_probe.py` | — | **11** | new tool + tests |

**40 new tests, none removed, none weakened, none skipped.** No Rust test count
changed because 12G changes no Rust source — which is itself a checkable claim
(the diff is empty).

### 12.2 Gate-by-gate against plan §5.6

| Plan §5.6 gate | Status | Evidence |
|---|---|---|
| Matrix rows match `nexa targets` and `nexa adapter list` | **met, machine-checked** | `tools/release/platform_matrix.py --check` → "7 target(s), 7 adapter(s), 14 evidence row(s), 2 verified row(s) each backed by a CI run id"; snapshots captured from the binary |
| Every "verified" row has a run id | **met** | the checker refuses `verified` without a CI entry whose `observed_status` is `success`; §5.1/§6.1 name the two rows and their run ids |
| No platform promoted without a run | **met** | no status differs from what the binary reports; `aarch64-linux-android` deliberately held at `planned` (§5.2) |
| Unsupported UI APIs documented | **met** | `docs/release/UI_CAPABILITY_INVENTORY.md` (13 sections, 88 bullets), checked by `ui_inventory_check.py` |
| `OQ-*` UI families remain LIMITATION unless an owner resolves them | **met** | no OQ resolved; the inventory references ten open UI questions and the checker validates every id against `docs/` |
| Text/i18n: verify only what the shaper does, on desktop | **met** | §9 (observation + typed errors), with `OQ-TXT-03/04/05` open and bidi/parity non-claims stated |
| Android matrix re-run + APK artifact | **met at the 12G head via the PR trigger**; `workflow_dispatch` refused (HTTP 403, token scope) | §7.1, §8.3 |
| Every platform row labelled with evidence | **met** | §5.1/§6.1 — each row carries a label, evidence cells and a limitation |

### 12.3 Audit findings from 12G (all fixed or recorded, none documented away)

| ID | Severity | Finding | Disposition |
|---|---|---|---|
| **A-12G-01** | Low (documentation accuracy) | 12F report labelled the third baseline number "ignored"; it is the **test-target** count (`ignored` is 0). | **Fixed** — cells corrected + dated correction note in `PHASE_12_12F_REPORT.md`; §3.3 records the parse rule. Numbers were never wrong. |
| **A-12G-02** | Low (documentation accuracy) | `KNOWN_LIMITATIONS.md` §9E claimed U+2212 "yields a labelled placeholder glyph"; observed behaviour is a typed `UnsupportedCharacter` + `[structural-error]` document (preview/SVG) and verbatim passthrough (TUI frame). | **Fixed** — §9E and inventory UI-09 now describe the three surfaces, cite the evidence and keep OQ-TXT-03/04/05 open. No code change: behaviour is fail-closed and loud; only the claim was wrong. |
| **A-12G-03** | Info (process) | Plan §5.6 item 1 wants run ids "at the RC head"; **no RC head exists**. | **Recorded** — run ids are cited with their real head SHAs (`0180b75` and the 12G head), never silently presented as RC-head evidence. |
| **A-12G-04** | Info (environment) | `gh workflow run android-9g.yml` → **HTTP 403** ("Resource not accessible by integration"): the sandbox token lacks `actions:write`, so manual dispatch (PD-6) cannot be executed here. | **Recorded** — the plan's "push or manual dispatch" is satisfied by the **pull_request** trigger, which produced a run at the 12G head (§8.3). No claim rests on a dispatch that never happened. |
| **A-12G-05** | Info (environment) | The 21 GB sandbox cannot hold two full test builds: the first 1.100.1 run died with `ld.bfd: final link failed: No space left on device`. | **Recorded** — scratch space cleared, re-run with `-j 2` reproduced the baseline exactly; not a code failure (12A hit the same ceiling). |
| **A-12G-07** | **Low–Medium (gate reliability)** | The Android API 35 `Canvas pixels + 9D input` job failed at `dcb8123` (run `51967486188`) on an injected-Enter focus race, while the app's layout/semantics/pixel assertions passed in the same job and the same assertions passed on API 31 in the same run. Observed once in four 12G runs. | **Not fixed — recorded with the exact required change** (§7.4: replace the fixed `sleep 5` before `keyevent 66` with a wait-for-`NEXA_UI_OK` + `dumpsys window` focus check, then bounded retry; **never relax the `outcome=dispatched` assertion**). Not assigned to 12G by plan §5.6, and a harness change here could only be "validated" by watching CI, which would make the fix a single-observation claim. Handed to 12H. |
| **A-12G-06** | Info (cosmetic CLI) | `nexa adapter list` prints the version in an 18-character field, but values like `>=21 (API level), NDK r25+` overflow it and shift the row, so column-parsing by offset silently mis-reads two of seven adapters. | **Recorded, not fixed.** No test pins this format; changing CLI output is outside 12G's verification scope. The matrix tool anchors its parser from both ends and is covered by tests pinning the real output, and the evidence file records the parsed values, not the raw columns. Pointer: 12H/owner. |

Severity vocabulary note: none of these is a product or security defect; A-12G-01/02 are *claim-accuracy* defects in release documents, which is why they were fixed rather than deferred (plan §7 B-2's spirit: a wrong claim in a user-facing document is not acceptable just because the behaviour is safe).

### 12.4 Commits (this phase) and 12G-head CI

| Commit | Contents |
|---|---|
| `f890e1b` | platform/adapter matrix tool + 18 tests, captured snapshots, evidence JSON with run ids, CI gate, report §1–§4, 12F "ignored"→"targets" correction |
| `c0696fc` | UI capability inventory (13 sections / 88 bullets) + checker + 11 tests, report §5–§6 |
| `86d7426` | text/i18n probe + 11 tests + six fixtures + evidence JSON, `KNOWN_LIMITATIONS` §9E and UI-09 corrections, report §7–§9 |
| `dcb8123` | report §10–§13, 12G-head CI ledger (§8.3) |
| `ece6d21` | §7.4 / A-12G-07: the API 35 input-job failure at `dcb8123` recorded, with the required change; §1 status, §8.3 ledger and §10 H-1 corrected — the earlier "no flake observed" claim was true when written and is now superseded |
| (this commit) | §8.3/§7.4: the final-head runs at `ece6d21` added — CI green including all three new gates, Android 6/6 green, APK 6,106,592 B |

12G-head CI evidence is recorded in §8.3;
`workflow_dispatch` was refused (A-12G-04) and the Android matrix at the 12G head
therefore comes from the pull_request trigger.

## 13. Handoff to 12H, preserved open questions, limits, evidence index

### 13.1 Handoff to 12H

12H owns the release decision and every required output. 12G hands it **inputs**,
not conclusions:

| # | What 12G hands over | Where | What 12H must decide or produce |
|---|---|---|---|
| 1 | Platform matrix with per-row labels, evidence and limitations | §5.1, `docs/release/evidence/platform_evidence.json`, `--markdown` output | `COMPATIBILITY_MATRIX.md`, row-for-row from this data (plan §5.7 verify) |
| 2 | Adapter tiers and honest readings | §6.1 | `SUPPORTED_FEATURES.md` rows for interop; keep `flutter`/`kotlin-jvm`/`react-native`/`wasm-plugin-host` as **designed** |
| 3 | UI limitation inventory (13 sections, 88 bullets, owners, fail-closed behaviour) | `docs/release/UI_CAPABILITY_INVENTORY.md` | fold into `KNOWN_LIMITATIONS.md`'s update and the readiness matrix's UI/mobile row |
| 4 | Text/i18n observed behaviour + the corrected §9E wording | §9, `docs/release/evidence/text_shaper_probe.json` | decide whether OQ-TXT-03/04/05 stay open (they must, absent an owner decision) |
| 5 | Android emulator evidence at two 12G heads + APK artifacts | §7.1, §8.3 | state the Android claim at RC-head strength, or keep it emulator-only |
| 6 | CI evidence ledger with run ids, heads and job names | §8, §8.3 | decide the final gate set; do **not** re-derive runs from badges |
| 7 | Five 12F handoff items with pointers | §10 | resolve or carry each (H-2/H-3/H-4 need owner decisions) |
| 8 | 12H precondition assessment | §11 | record the decision as `BLOCKED-PD-3` unless PD-3 is signed first |
| 9 | Seven audit findings, two already fixed | §12.3 | A-12G-06 (adapter-list column overflow) needs an owner |
| 10 | **A-12G-07**: Android API 35 input job flaked at `dcb8123` | §7.4 | fix the harness race as specified **or** state the flakiness before relying on this gate for an RC |

### 13.2 Preserved open questions and blocked decisions

Nothing in this phase resolved an open question or unblocked a decision:

| Item | Status after 12G |
|---|---|
| `OQ-TXT-03`, `OQ-TXT-04`, `OQ-TXT-05` | **OPEN** — §9 verified behaviour only; no owner decision was taken |
| `OQ-UI-21`, `OQ-UI-20`, `OQ-UI-22`, `OQ-UI-23`, `OQ-PRV-01` | **OPEN** — referenced by the inventory, untouched |
| `OQ-A11Y-02/03/05`, `OQ-RND-05`, `OQ-GFX-02/03` | **OPEN** — referenced by the inventory, untouched |
| `OQ-EDT-01` | **OPEN** — the 12G plan contains no formatter work, so it was not touched; the register still lists 12E as owner (recorded discrepancy, unchanged) |
| `OQ-3` Android 9A experiment | **skipped-by-design** in every run (manual/opt-in) |
| **BLOCKED-PD-3** (security-disposition standard) | **still BLOCKED** — assessed in §11, not resolved |
| **BLOCKED-PD-9** (device/other-host evidence) | **still BLOCKED** — no device, no macOS/Windows runner |
| **BLOCKED-PD-11** (frozen front end) | **preserved** — `git diff` on the frozen crates is empty |
| **12E-2** (Core-debt work) | **still BLOCKED** |
| F-12D-04 (parser nesting) | **Medium, unchanged** — 12F's PD-14 evaluation stands; 12G did not re-open it |

### 13.3 Limits of this phase (PD-9 and plan §6)

Verified nowhere in 12G, and claimed nowhere: physical Android devices, TalkBack,
on-device RTL/CJK rendering, macOS, Windows, iOS, arm64 Linux execution, emulator
execution *inside this sandbox* (no KVM), independent (second-host) rebuilds,
third-party reproduction, and any publication or signing act. The platform matrix
is the place these absences are visible per row, which is why the two `verified`
rows carry both a CI run and a local re-run.

### 13.4 Evidence index

| Artifact | What it is |
|---|---|
| `docs/release/evidence/platform_targets.txt` | verbatim `nexa targets` output (7 rows), captured from the binary |
| `docs/release/evidence/platform_adapters.txt` | verbatim `nexa adapter list adapters --verify` output (7 rows) |
| `docs/release/evidence/platform_evidence.json` | 14 evidence rows: status, support level, limitation, CI run ids / local commands |
| `docs/release/evidence/text_shaper_probe.json` | per-fixture exit code, shaped runs with x positions, structural errors, `text_metrics` id |
| `benchmarks/workloads/i18n/{latin,rtl,cjk,mixed,emoji,unmapped}.nx` | the six text fixtures (committed so the probe is reproducible) |
| `docs/release/UI_CAPABILITY_INVENTORY.md` | 13 sections / 88 bullets with surface, owner, fail-closed behaviour, OQs |
| `tools/release/platform_matrix.py`, `ui_inventory_check.py`, `text_shape_probe.py` (+ tests) | the three checks that keep the above honest; all three run in `ci.yml` |

### 13.5 Closing statement

Phase 12G delivered the platform, interop, Android, UI-inventory and text/i18n
verification the plan assigns to it, with machine-checked evidence and with two
documentation inaccuracies corrected rather than inherited. It also caught a
**flaky Android gate** in its own final run and reported it as a finding with a
required change (§7.4) rather than citing only the three green heads. It produced **no**
release decision, **no** RC, **no** SBOM/checksum/provenance artifact, **no**
onboarding documentation and **no** PD-3 resolution, because those are 12H's and
the owner's. **Phase 12 remains `INCOMPLETE`.** 12G stops here.
