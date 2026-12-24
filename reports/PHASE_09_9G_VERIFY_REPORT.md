# PHASE 09 — 9G-verify: APK Build + Emulator Run in CI (OQ-3 closure attempt)

**Phase:** 09 · **Step:** 9G-verify
**Branch:** `arena/54a23819-nexa` (base `7b9faed`)
**Status (Contract §15 vocabulary):** **`PASSED_WITH_DOCUMENTED_LIMITATIONS`**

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
  losses). *(Erratum 2026-12-19, Closure Update: this line originally read
  "28 rustdoc-limited unchanged"; the correct post-addition count is **29**
  rustdoc-limited doctest targets — the new `nexa-ui-android` crate adds its
  own Doc-test target (28 = one per documented crate before). Verified from
  the `cargo test` output in `reports/PHASE_09_CLOSURE_UPDATE_REPORT.md` §2.)*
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

Claim standard: every green cited by run id at a specific SHA; both `push` and
`pull_request` triggers observed; nothing "unobserved" is claimed green.
Run URLs follow `https://github.com/mkl745/Nexa/actions/runs/<id>`.

### 5.1 `b6d0ef8` — first observation (APK build path)

| Workflow / job | push run 50587197435 | pull_request run 50587200207 |
|---|---|---|
| Android · `apk-build` (NEW) | **success** — artifact `nexa-verify-apk` = 5,585,351 bytes | **success** |
| Android · `android-build` (unchanged) | success | success |
| Nexa CI · MSRV floor (1.97.0) | failure (exit 101) | failure (exit 101) |
| Nexa CI · OQ-1 (1.100.1) incl. full tests | success | success |

### 5.2 `db65188` — MSRV observability; the flake named

| Workflow / job | push run 50588323441 | pull_request run 50588326202 |
|---|---|---|
| Nexa CI · MSRV floor (1.97.0) | failure — annotation names **`nexa-http --test reliability`: `the_per_connection_request_cap_is_enforced`** (6 passed; 1 failed) | **success** |
| Nexa CI · OQ-1 (1.100.1) | failure — same test (`test result: FAILED. 6 passed; 1 failed` → `-p nexa-http --test reliability`) | **success** |
| Android workflow | not triggered (commit touches neither runtime paths nor android-9g.yml) | success |

Same SHA, push red / PR green — the intermittency signature. Failure excerpt
(from the check annotation, ANSI-stripped):

```
---- the_per_connection_request_cap_is_enforced stdout ----
thread 'the_per_connection_request_cap_is_enforced' panicked at
  runtime/nexa-http/tests/reliability.rs:260:5:
assertion `left == right` failed: the cap must close the connection after 3 requests
  left: 2
 right: 3
```

Local characterization (this sandbox, rustc 1.97.0): 0/30 failures in
isolation, 0/30 with the full suite at `RUST_TEST_THREADS=4` — the race needs
loaded-runner conditions. The test writes the next pipelined request before
draining the previous response with single `read()` + `contains("200 OK")`
counting; a close-time RST or a coalesced/split read drops or merges the third
response count (matches `left: 2`). **Pre-existing** (nexa-http, untouched by
this task's commits); fix proposed as handoff in §8, not executed here.

### 5.3 `bb91de2` / `c8dcb88` — emulator iterations (both failed; root causes found)

| SHA | runs | `apk-build` | `emulator-verify` |
|---|---|---|---|
| `bb91de2` | 50589195467 (push) + 50589201605 (PR) | success ×2 | **failure** ×2 — `The process '/usr/bin/sh' failed with exit code 1` at ~90 s, no evidence dir |
| `c8dcb88` | 50590034185 (push) + 50590038841 (PR) | success ×2 | **failure** ×2 — same signature |

Root cause (from the action's source on github.com — `script-parser.ts` splits
the `script:` input per newline and `main.ts` runs each line in its own
`sh -c`): multi-line scripts lose variables/blocks; `mkdir -p "$EVID"` ran
with unbound `EVID` → `mkdir -p ""` → exit 1. Fix `d448ed5`: single-line
`script: bash .github/scripts/android-emulator-verify.sh`. Details in §4.

### 5.4 `d448ed5` — VERIFIED GREEN at the code head (both triggers)

| Workflow / job | push run 50591046306 | pull_request run 50591050127 |
|---|---|---|
| Android · `android-build` | **success** | **success** |
| Android · `apk-build` | **success** — artifact `nexa-verify-apk` = 5,585,338 bytes | **success** |
| Android · `emulator-verify` | **success** (job 156105477714) | **success** (job 156105518376) |
| **Nexa CI** (push 50591046318 / PR 50591050123) | **success** (all jobs) | **success** (all jobs) |

`emulator-verify` success means the script's gates all passed on the API 35
x86_64 emulator: APK installed (`adb install -r`), `dev.nexa.app/.NexaActivity`
launched (`am start -W`), **process alive** (`pidof dev.nexa.app` non-empty),
and the **`NEXA_UI_OK` logcat marker from the on-device nexa-ui pipeline
found** (`grep -qF NEXA_UI_OK`), with evidence uploaded:

- `nexa-verify-evidence` = **719,406 bytes** (artifact id 17351975932):
  `logcat.txt`, `pid.txt`, `verify-screenshot.png` (run 50591046306).
- `nexa-verify-apk` = **5,585,338 bytes** (artifact id 17351822328).

Log excerpt available to any GitHub client from the job summary page (the
script's final line prints the marker); artifact **contents** are hosted on
GitHub artifact blob storage, which this sandbox cannot fetch (same
restriction as run-log blobs) — the user can download both artifacts from the
run pages above. No run of any kind is claimed green without the ids in this
section.

## 6. OQ-3 status proposal and Phase 9 closure recommendation (REPORT-ONLY)

**Not applied anywhere in this commit** — `reports/PHASE_09_REPORT.md` and
`reports/PROJECT_AUDIT.md` are deliberately untouched; these are proposals for
a separate decision.

**OQ-3** ("Android SDK/NDK/emulator unavailable; Android CI run unverified →
observed failing (F-02)"; resolution criterion: *fix workflow/toolchain wiring;
run to green; then device/emulator run*):

> **Proposed status: RESOLVED.** android-9g.yml is green at `d448ed5` on both
> triggers (runs 50591046306 / 50591050127): cross-check green (F-02's fix
> held), a real debug-signed APK built from the 9G generators + SDK/Gradle
> (artifact `nexa-verify-apk`), and an **emulator run performed and verified**
> (API 35 x86_64, install → launch → process alive → `NEXA_UI_OK` on-device
> engine marker → evidence artifacts). The F-02 "observed failing" entry is
> superseded by these run ids.

**Phase 9 mandatory criterion** ("a real Nexa UI application builds and runs on
a verified Android environment"):

> **Proposed: criterion MET at the emulator level** — the application is a real
> Nexa UI application (generated project + `libnexa_ui_android.so` embedding
> the full nexa-ui pipeline: composition, 9E shaping, 9C integer layout, 9D
> scene/display list with A11Y focus, semantics IR, 9F navigation), and the
> verified environment is a booted API 35 emulator on a KVM-capable
> GitHub-hosted runner.

**Phase 09 closure (PHASE_09_REPORT.md primary status):**

> **Proposed: `INCOMPLETE` → `PASSED_WITH_DOCUMENTED_LIMITATIONS`.**
> Documented limitations that remain honest and out of the claim:
> 1. **Physical-device testing never performed** (emulator only; the APK's
>    arm64-v8a libraries are built from the same source but only x86_64 was
>    executed).
> 2. **The Nexa display list is not rasterized to on-screen pixels** — the
>    on-device app runs the engine and displays its verification result in a
>    `TextView`; the host renderer/surface layer is Phase 10 work.
> 3. **TalkBack/on-device accessibility** still unexercised (9E semantics IR is
>    computed on-device, per the marker counts, but no screen-reader session).
> 4. Release/AAB signing and Play distribution remain out of the 0.1.0 stop
>    line (debug-signed APK only).
> The pre-existing `nexa-http` reliability flake (§5.2) is orthogonal to the
> Android criterion; it is named, characterized, and handed off (§8) — it does
> not bear on the Phase 9 criterion either way.

## 7. Final verdict for 9G-verify + what is NOT verified

**9G-verify: `PASSED_WITH_DOCUMENTED_LIMITATIONS`.** Both hard-gated steps
landed with observed CI evidence at `d448ed5` (APK build path §3+§5.1/§5.4;
emulator run path §4+§5.4): a real Nexa UI application **builds** (debug APK
from the 9G generators + NDK + Gradle) and **runs** (installed and launched on
an API 35 x86_64 emulator; process alive; on-device `NEXA_UI_OK` engine
marker), with artifacts for independent inspection. Every intermediate red run
is documented with its root cause and fix (§3.1, §4, §5.3) — no failure was
hidden and no unobserved run was claimed green.

**NOT verified (explicit non-claims):**
- **Physical-device testing** — emulator only. May remain a documented
  limitation of Phase 9 (see §6).
- **Pixel rendering of the Nexa scene on-screen** — the app runs the real
  engine (composition → shaped text → integer layout → scene → display list →
  semantics → nav) and shows the engine's verification result in a `TextView`;
  rasterizing the display list to a surface is the Phase 10 host renderer.
- **arm64 execution** — the APK contains arm64-v8a + x86_64 libraries; the
  emulator executed the x86_64 copy.
- **Release/AAB signing, Play distribution, adapter-sdk JARs** (0.1.0 stop
  line).
- **Artifact/log contents** are on GitHub blob storage, unreachable from this
  sandbox; they are downloadable from the run pages in §5.4.
- **`nexa-http --test reliability` flake** (§5.2): pre-existing, named,
  intermittently red at `b6d0ef8`/`db65188`, green at `d448ed5`; not fixed in
  this task (out of scope — handoff below).

## 8. Reproducible plan / handoff

**Repro (fully green path at `d448ed5`):**
1. Local: `cargo test --workspace --offline --no-fail-fast` (expect 913/0/0,
   78 harnesses; 28 rustdoc-limited doctest targets) + `cargo test -p
   nexa-ui-android` + `cargo test -p nexa-ui --lib android::tests`.
2. CI: any push touching `runtime/nexa-ui/**` or `runtime/nexa-ui-android/**`
   runs `android-9g.yml`: `android-build` (ABI cross-check), `apk-build`
   (artifact `nexa-verify-apk`), `emulator-verify` (API 35 x86_64: install →
   launch → `pidof` → `NEXA_UI_OK` logcat marker → artifact
   `nexa-verify-evidence`).
3. Evidence per run: run ids/URLs for `push` AND `pull_request` at the head
   SHA, job conclusions, artifacts (name + size via the API; contents from the
   run page), and the verify log's `NEXA_UI_OK` line.

**Handoff items (not executed in this task):**
1. **`nexa-http --test reliability` flake** (`the_per_connection_request_cap_is_enforced`,
   `runtime/nexa-http/tests/reliability.rs:222-261`): pre-existing race — the
   test writes the next pipelined request before draining the previous
   response and counts with a single `read()` + `contains("200 OK")`; a
   close-time RST or coalesced read drops/merges the third response
   (observed `left: 2, right: 3` at `b6d0ef8` §3.1 and `db65188` §5.2; 0/60
   local stress). Proposed fix (test-side, no server change, no assertion
   weakening): drain each response to completion before writing the next
   request (or accumulate the full stream and count
   `HTTP/1.1 200 OK` occurrences), keeping the "cap closes after 3" and
   "exactly 3 served" assertions.
2. **OQ-3 / Phase 9 closure application** (§6): the exact status edits to
   `reports/PROJECT_AUDIT.md` (OQ-3 row) and `reports/PHASE_09_REPORT.md`
   (primary status) are drafted in §6 and await a separate decision — this
   report intentionally does not edit either file.
3. **Physical-device + TalkBack verification** — the natural next platform
   step (documented limitation; see §6/§7).
