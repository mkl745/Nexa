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
   the 12G head with all six jobs green and its APK artifact located; the UI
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
4. The **12H precondition is not met**: PD-3 is still BLOCKED, so the Phase 12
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

Jobs observed: `Build Nexa UI for Android (API 35+, NDK r28+)`, `Build debug APK
from 9G generators (API 35)`, `API 35 Canvas pixels + 9D input (x86_64)`,
`API 31 Canvas pixels + 9D input (x86_64)`, `API 30 reports shaped text
unsupported (x86_64)`, `API 26 reports shaped text unsupported (x86_64)`.

The 12G-head dispatch (and its run id) is recorded in §8.3 once it completes; if
the dispatch is unavailable from this sandbox, §8.3 says so explicitly and the
run above remains the newest observed evidence, labelled as the 12F head rather
than quietly presented as the 12G head.

### 7.2 APK artifact verified

`nexa-verify-apk` — **6,106,585 bytes**, attached to run `51946211331`, alongside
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

### 8.3 12G-head runs

| Workflow | Run id | Head | Observed |
|---|---|---|---|
| (to be filled by the 12G-head push of this report's commits) | — | — | — |

*This row is completed in §12.4 with the run ids observed at the 12G head. If a
workflow could not be observed at that head, the cell says `unobserved` and the
report does not substitute an older run.*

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
