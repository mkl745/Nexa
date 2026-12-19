# PHASE 09 — 9G: Android Platform Integration Report

**Phase:** 09 · **Step:** 9G (Android Platform Integration)
**Branch:** `arena/cbd20d8a-nexa` (base `2cd4b6c` — 9F-impl complete)
**Status:** **PARTIAL (CI-DRIVEN)** — pure-Rust Android lifecycle mapping, project
generation scaffold, local unit tests, and GitHub Actions workflow committed. Actual
Android SDK/NDK compilation and device/emulator runs are **NOT verified in this sandbox**
(no JDK, Android SDK, NDK, Gradle, or adb installed; CI run pending).

---

## 1. Pre-condition gate and environment findings

- **Baseline:** `reports/PHASE_09_9F_IMPL_REPORT.md` = **905 passed / 0 failed / 0 ignored
  across 73 harnesses** (28 rustdoc-limited doctest targets accepted).
- **Toolchain:** Rust 1.97.0 (`/tmp/arena-rust-installed`), `CARGO_HOME=/tmp/cargo-home`.
- **Android environment check (local sandbox):**
  - `JAVA_HOME`: unset
  - `ANDROID_HOME`: unset
  - `ANDROID_NDK_HOME`: unset
  - `javac`, `java`, `gradle`, `sdkmanager`, `adb`: **NOT FOUND**
- **Consequence (OQ-3):** Local Android build/run cannot be performed in this sandbox.
  Delivery uses a CI-driven GitHub Actions workflow (`.github/workflows/android-9g.yml`)
  that installs JDK 17, Android SDK API 35, and NDK r28 (`28.0.12433566`), adds
  `aarch64-linux-android` and `x86_64-linux-android` targets, and runs `cargo check` /
  `cargo test` for Android ABIs.

## 2. Deliverables

| File | Contents |
|---|---|
| `runtime/nexa-ui/src/android/mod.rs` | Public module exports. |
| `runtime/nexa-ui/src/android/lifecycle.rs` | `ActivityEvent` (`Create`, `Start`, `Resume`, `Pause`, `Stop`, `Destroy`, `BackPressed`), `AndroidLifecycleAction`, and pure `map_activity_event` (wiring to 9B.4 `tree_shutdown` and 9F `NavStack::back()`). |
| `runtime/nexa-ui/src/android/project.rs` | `AndroidAbi` (`Arm64V8a`, `X86_64`), `AndroidPermission` (`Internet`, `AccessNetworkState`), `AndroidProjectConfig`, `generate_android_manifest`, `generate_app_build_gradle` (release signing reads `NEXA_KEYSTORE_*` env vars only — **no signing keys in repo**), `generate_settings_gradle`. |
| `runtime/nexa-ui/src/android/tests.rs` | 3 SDK-free unit tests. |
| `.github/workflows/android-9g.yml` | GitHub Actions workflow provisioning JDK 17, Android SDK API 35, NDK 28.0.12433566, Rust 1.97.0 Android targets, and running `cargo check` + `android::tests`. |

Registered `pub mod android;` in `runtime/nexa-ui/src/lib.rs`.

## 3. Verification

- **Local unit tests:** `cargo test -p nexa-ui --offline --lib android::tests`: **3 passed / 0 failed**.
- **Full workspace regression:** **908 passed / 0 failed / 0 ignored** across 73 harnesses
  (905 baseline + 3 new).
- **Android CI workflow:** `.github/workflows/android-9g.yml` **committed; CI run pending**
  (not observable from inside this offline sandbox).
- **Local Android build/APK/AAB/device run:** **NOT RUN** (SDK/NDK absent).

## 4. Remaining gaps & handoff

- Concrete JNI/NDK `cdylib` shim (`nexa_ui_android`), Android `Renderer` Canvas/View
  backend, `EditText` native leaf hosting, Choreographer frame-tick pump, and
  `AccessibilityNodeInfo` mapping require CI/device execution in a full Android SDK/NDK
  environment.
- Deferred wiring from 9F: `NavStack` / `TransitionState` composition into `DisplayList`
  v2 transform/opacity commands (`OQ-ANI-03`) remains documented for follow-up.
- **9I (sample app):** partially unblocked for pure-Rust/headless flows; blocked on
  Android SDK/NDK CI verification for APK packaging.

**Stop here as instructed — 9I not started.**
