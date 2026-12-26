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
