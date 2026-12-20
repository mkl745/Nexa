# PHASE 09 — 9G-verify: APK Build + Emulator Run in CI (OQ-3 closure attempt)

**Phase:** 09 · **Step:** 9G-verify
**Branch:** `arena/54a23819-nexa` (base `7b9faed`)
**Status:** **IN PROGRESS** — this section is filled per hard-gate step; §5–§7
are completed after CI runs are observed. Final status is in §7.

Verdict vocabulary: PASSED / PASSED_WITH_DOCUMENTED_LIMITATIONS / INCOMPLETE /
BLOCKED. No green claim without an observed run id at the branch head SHA.

---

## 1. Task and scope

Attempt to close the last mandatory Phase 9 criterion — *"a real Nexa UI
application builds and runs on a verified Android environment"* — and with it
OQ-3, by extending Android CI to (1) build a real debug-signed APK from the 9G
generators + Android SDK/Gradle, (2) boot an API 35 emulator (x86_64, KVM on
GitHub-hosted runners), (3) install the APK, launch
`dev.nexa.app/.NexaActivity`, and verify the app runs (process alive + expected
logcat marker from the on-device engine + evidence artifacts).

In scope: APK build path, emulator run path, workflow(s), observed runs,
this report. **Report-only** for OQ-3/Phase-9 closure proposals —
`reports/PHASE_09_REPORT.md` is NOT edited here. Out of scope: Phase 10, Core
debts, other OQs, frozen parser/sema/HIR.

## 2. Pre-condition gate and environment findings

- **Baseline pre-check (run BEFORE any change):** `cargo test --workspace
  --offline --no-fail-fast` = **910 passed / 0 failed / 0 ignored across 77
  harnesses** (28 rustdoc-limited doctest targets excluded). Matches
  `reports/HYGIENE_FIX_2_REPORT.md` exactly → GO.
- **Toolchain:** Rust 1.97.0 provisioned at `/tmp/arena-rust-installed/prefix/bin`
  (`CARGO_HOME=/tmp/cargo-home`, offline).
- **Local Android stack probes (all negative):** `java`, `javac`, `sdkmanager`,
  `avdmanager`, `adb`, `emulator`, `gradle`, `ndk-build`, `cmake`, `ninja` —
  **not found**; `JAVA_HOME`/`ANDROID_HOME`/`ANDROID_SDK_ROOT` unset; `/dev/kvm`
  absent; nproc = 2. → Local APK build/emulator is infeasible here; verification
  is **CI-driven** on GitHub-hosted runners (KVM available there). This matches
  the 9G report's environment findings.

## 3. APK build path (step 1 — hard gate)

**Design:** the 9G generator (`runtime/nexa-ui/src/android/project.rs`) was
insufficient for a real APK (no root build file, no repository wiring, no
activity source, no native library, no materializer). Minimal extension +
one new FFI crate:

| Deliverable | Contents |
|---|---|
| `runtime/nexa-ui-android/` (NEW crate) | `verify_app_run()` runs the real nexa-ui pipeline on-device (9B composition, 9E `TextPipeline::shape` → `TextBinding` → `DrawText`, 9C `layout_committed`, 9D `build_scene` + `emit_display_list` incl. A11Y focus, `build_semantics`, 9F `NavStack` push/back) and formats the `NEXA_UI_OK …` marker; `nexa_ui_verify_run()` C ABI entry (safe-only: `CString::into_raw` + `Box::leak`); 2 host tests. `staticlib` + `rlib`. |
| `runtime/nexa-ui-android/jni/jni_bridge.c` (NEW) | JNI glue compiled against the NDK's real `jni.h` (`Java_dev_nexa_app_NexaActivity_verifyNative` → `NewStringUTF`; `JNI_OnLoad`). Zero hand-rolled JNI bindings. |
| `runtime/nexa-ui-android/README.md` (NEW) | Build/link commands, scope of the verify, documented lint exception, explicit non-goals. |
| `runtime/nexa-ui/src/android/project.rs` (EXTENDED) | `generate_settings_gradle` extended with `pluginManagement` + `dependencyResolutionManagement` (google()/mavenCentral() — without these AGP cannot resolve); NEW `generate_root_build_gradle` (AGP 8.7.3, `apply false`), `generate_gradle_properties`, `generate_activity_java` (`NexaActivity.java`: `System.loadLibrary`, `native String verifyNative()`, `TextView` result + `Log.i("NexaVerify", …)` failure marker). |
| `runtime/nexa-ui/src/android/tests.rs` (EXTENDED) | New SDK-free generator test (settings/root/props/activity content assertions) — `android::tests` 4/0. |
| `runtime/nexa-ui/examples/gen_android_app.rs` (NEW) | Materializes the full Gradle project tree from the generators. |
| `.github/workflows/android-9g.yml` (EXTENDED) | New `apk-build` job: generate project → `cargo build -p nexa-ui-android --release` for `aarch64-linux-android` + `x86_64-linux-android` → NDK clang links `jni_bridge.c` + staticlib → `libnexa_ui_android.so` into `app/src/main/jniLibs/<abi>/` → Gradle 8.10.2 (`gradle/actions/setup-gradle`) `:app:assembleDebug` → **debug-signed** APK uploaded as artifact `nexa-verify-apk`. Paths trigger extended with `runtime/nexa-ui-android/**`. |

**Signing:** debug keystore only (AGP default). No keystore/secret anywhere in
the repo (the generator's release `signingConfigs` reads `NEXA_KEYSTORE_*` env
vars and stays inert).

**Documented lint exception (unavoidable FFI boundary):** the workspace sets
`unsafe_code = "forbid"`; exporting the C symbol `nexa_ui_verify_run` requires
`#[unsafe(no_mangle)]`, which the lint rejects ("declaration of a no_mangle
function"). `runtime/nexa-ui-android/Cargo.toml` scopes `unsafe_code = "allow"`
to this one crate (mirroring all other workspace lints), with the reason in the
manifest and README. Property preserved: **zero `unsafe { }` blocks, zero raw
pointer dereferences** in the crate; raw JNI access lives only in
`jni_bridge.c`. No gate was weakened for any other crate; the fmt gate is
untouched (record-only diff count stays **256**).

**Local verification of step 1 (sandbox, host target):**

- `cargo test -p nexa-ui-android` → **2 passed / 0 failed**.
- `cargo test -p nexa-ui --lib android::tests` → **4 passed / 0 failed**.
- `cargo run -p nexa-ui --example gen_android_app -- /tmp/nexa-app` → all 6
  project files materialized (settings/root/gradle.properties/app build file/
  manifest/activity source).
- `cargo clippy -p nexa-ui-android -p nexa-ui` → clean (only pre-existing
  vendored ttf-parser warnings, record-only).
- `rustfmt --check` on all touched files → clean; `cargo fmt --all -- --check`
  record-only diffs = **256** (unchanged).
- Workspace aggregate after additions: **913 passed / 0 failed / 0 ignored
  across 78 harnesses** (+3 = 2 new verify tests + 1 new generator test; no
  losses; 28 rustdoc-limited unchanged).
- Workflow YAML parses (job graph: `android-build`, `apk-build`).

**NOT verifiable locally:** the Gradle/AGP/aapt2 build, NDK clang link, and the
APK itself — no JDK/SDK/NDK/Gradle in the sandbox (§2). The `apk-build` job is
committed here for CI observation (§5).

### 3.1 Red-run episode at `b6d0ef8` (MSRV floor) and the observability fix

The first observation run of step 1 (`b6d0ef8`, runs 50587197435 push +
50587200207 pull_request) returned:

| Job | push 50587197435 | pull_request 50587200207 |
|---|---|---|
| Android · `apk-build` (new) | **success** (artifact `nexa-verify-apk` = 5,585,351 bytes) | **success** |
| Android · `android-build` (unchanged) | success | success |
| Nexa CI · MSRV floor (1.97.0) | **failure** (exit 101, step "Format, lint and test") | **failure** (same) |
| Nexa CI · OQ-1 gate (1.100.1) incl. clippy + `cargo test --workspace` + doc-tests | success | success |
| Nexa CI · interop / docs | success | success |

The MSRV step combined fmt + clippy + tests in one shell **without failure-tail
annotations** (the OQ-1 steps have them, Hygiene-2 precedent), so the exact
failing command/test is not recoverable from the checks API (log blobs are not
readable by all clients). Timing forensics from the jobs API (OQ-1 calibrates:
build 14 s, clippy 9 s, full tests 71 s on the same runner class) put the 87 s
MSRV step failure in the **test phase** (fmt exits 1 on diffs — the step exited
**101**, i.e. cargo test/clippy). The identical test set passed on 1.100.1 in
the same CI environment at the same SHA (including the new nexa-ui-android and
android tests), and locally: `cargo test --workspace --lib --tests` under
rustc 1.97.0 (same rustc/clippy/rustfmt commit hash as CI's dtolnay 1.97.0) =
913/0/0, repeat runs incl. `RUST_TEST_THREADS=4` = 913/0/0.

**Fix committed with this section:** the MSRV gate is split into three steps
(fmt / clippy / tests) with the OQ-1-style failure-tail annotations (ANSI
stripped, `panicked|failures:|test result: FAILED|^error` extraction). **The
commands and flags are byte-identical — diagnostics only; no gate weakened.**
The next push names the failure if it recurs; if the gate passes, this episode
is recorded as a flake of unknown test attribution (never claimed green
without run ids).

## 4. Emulator run path (step 2 — hard gate)

**Design:** a separate `emulator-verify` job (`needs: apk-build`) consumes the
`nexa-verify-apk` artifact and runs it on a real Android environment:

| Deliverable | Contents |
|---|---|
| `.github/workflows/android-9g.yml` → `emulator-verify` job | `actions/download-artifact` (APK) → KVM udev enable (GitHub-hosted `ubuntu-latest` exposes `/dev/kvm`) → `reactivecircus/android-emulator-runner@v2` with **API 35, `google_apis`, x86_64** (the task's preferred arch; arm64 fallback not needed — the x86_64 image is available), 2 cores / 2048 M RAM, animations disabled → verification script → evidence artifact `nexa-verify-evidence` (`if: always()`). |

**Verification script (the definition of "the app actually runs"):**

1. `adb install -r app-debug.apk` (debug-signed; from the artifact — no rebuild).
2. `adb shell am start -W -n dev.nexa.app/.NexaActivity` — launches the
   generated activity that loads `libnexa_ui_android.so` and runs the real
   nexa-ui pipeline.
3. **Process alive:** `adb shell pidof dev.nexa.app` non-empty after 8 s
   (startup crash → empty → job fails with the logcat tail as annotation).
4. **Expected logcat marker:** `adb logcat -d` must contain `NEXA_UI_OK` —
   emitted by `Log.i("NexaVerify", verifyNative())` where the string is
   produced by `nexa_ui::android`-level engine execution **on the emulator**
   (composition → 9E shaping → 9C layout → 9D scene/display list → semantics →
   9F nav). Marker presence = the pipeline completed on-device.
5. **Evidence artifacts:** full `logcat.txt`, `pid.txt`, `verify-screenshot.png`
   uploaded as `nexa-verify-evidence` even when the job fails.

Failure modes are self-identifying (install/launch failure, process dead,
marker missing) via `::error` annotations with logcat tails — the same
checks-API observability convention as the MSRV/OQ-1 gates. The script avoids
pipeline subshell state (explicit per-command failure flags) so the verdict
cannot be masked by a stray exit code.

**NOT verifiable locally:** emulator boot, install, and launch — no SDK/adb/KVM
in the sandbox (§2). Committed here for CI observation (§5).

**Iteration log (observed CI failures, root causes found and fixed):**

1. `bb91de2` (runs 50589195467 + 50589201605) and `c8dcb88` (runs 50590034185 +
   50590038841): the emulator step failed at ~90 s with `The process
   '/usr/bin/sh' failed with exit code 1`, no `verify-evidence/` directory, and
   no custom annotations. Diagnosis from the action's source
   (`ReactiveCircus/android-emulator-runner` `src/script-parser.ts` +
   `src/main.ts`, fetched from github.com): **the `script:` input is split per
   newline and each line runs in its own `sh -c`** — a multi-line script loses
   every variable and if-block across lines (`mkdir -p "$EVID"` executed with
   an unbound `EVID` → `mkdir -p ""` → exit 1). The earlier `pipefail` theory
   (dash rejecting `set -o pipefail`) was a same-class symptom, not the root
   cause. Fix: the full verification lives in
   `.github/scripts/android-emulator-verify.sh` (bash, `bash -n` clean), and
   the `script:` input is the single line `bash
   .github/scripts/android-emulator-verify.sh`. The 90 s before failure is the
   action's SDK component install + AVD creation + emulator boot (which
   evidently reached the script phase in both run sets).

**Note on run observation:** `android-9g.yml` triggers only when
`runtime/nexa-ui/**`, `runtime/nexa-ui-android/**`, or the workflow file
itself changes; commits touching only `ci.yml`/reports do not start it (this
was observed at `db65188`: the Android workflow did not trigger on push).

## 5. Observed CI runs (ids, URLs, log excerpts)

_(Filled after the pushes are observed via the checks API. Claim discipline:
green runs are cited by run id at the branch head SHA; anything not observed is
reported as "committed; run unobserved", never as green.)_

## 6. OQ-3 status proposal and Phase 9 closure recommendation (REPORT-ONLY)

_(Filled in the final section after §5. This report does not edit
reports/PHASE_09_REPORT.md or any OQ entry — proposals only.)_

## 7. Final verdict for 9G-verify + what is NOT verified

_(Final.)_ **Status: IN PROGRESS** until §5–§6 are filled.

Explicitly out of scope / never claimed here:
- **Physical-device testing** (emulator only; may remain a documented
  limitation of Phase 9).
- **Pixel rendering of the Nexa scene on-screen** — the on-device app runs the
  real engine (composition → shaped text → integer layout → scene → display
  list → semantics → nav) and displays the engine's verification result in a
  `TextView`; rasterizing the display list to a surface is the Phase 10 host
  renderer. The APK visibly shows only the marker text.
- **arm64 execution** — the APK contains arm64-v8a + x86_64 libraries (built
  from the same source); the emulator executes the x86_64 copy.
- Release/AAB signing, Play distribution, adapter-sdk JARs (0.1.0 is the
  documented Phase 9 stop line).

## 8. Reproducible plan / handoff

1. Local: `cargo test --workspace --offline --no-fail-fast` (expect 913/0/0,
   78 harnesses) + `cargo test -p nexa-ui-android`.
2. CI: push to `arena/54a23819-nexa`; `android-9g.yml` runs `android-build`
   (unchanged cross-check), `apk-build` (APK artifact `nexa-verify-apk`),
   `emulator-verify` (boot API 35 x86_64, install, launch, verify
   `NEXA_UI_OK`, evidence artifacts `nexa-verify-evidence`).
3. Evidence to collect per run: run ids/URLs for `push` AND `pull_request` at
   the head SHA, job conclusions, and the verify log lines (marker + pid).
4. If the emulator job cannot run/complete: the exact failure (runner/KVM/
   arch/SDK/Gradle) is recorded in §5 and the sub-item verdict is BLOCKED with
   the gap and this plan — no verified-Android claim without evidence.
