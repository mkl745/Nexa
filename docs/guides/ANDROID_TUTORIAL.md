# Android Tutorial: from Nexa UI to a CI-verified APK

> **Status (2026-12-26):** be honest with yourself before building on this:
> Android verification in this repository is **emulator-only, CI-only**. No
> physical-device claim exists (decision PD-9 — devices are not provisioned
> for Phase 12). There is no stable `nexa android …` CLI flow yet; the
> supported path today is the 9G generator + `android-9g.yml` CI workflow.
> Every step is labelled **tested-here** (executed 2026-12-26 in the Phase
> 12H sandbox) or **CI-only** (runs on GitHub-hosted emulators) or
> **unverified** (nobody has run it in either place).

## 0. What exists and what does not

| Layer | Artifact | Status |
|---|---|---|
| UI engine | `runtime/nexa-ui` (layout, render, text, a11y, nav, animation) | tested in CI + host suites |
| Android scaffold generator | `runtime/nexa-ui/examples/gen_android_app.rs` | **tested-here** (below) |
| JNI bridge + Canvas renderer | `runtime/nexa-ui-android` (+ `Api31GlyphRenderer`) | CI-only |
| APK assembly | Gradle 8.10.2 via `android-9g.yml` | CI-only |
| Emulator matrix | API 26 / 30 / 31 / 35 (x86_64) Canvas + input checks | CI-only; one observed flake (A-12G-07, §7.4 of the 12G report) |
| Physical devices, TalkBack, on-device RTL/CJK | — | **does not exist; unverified everywhere** |

## 1. Generate the Android project scaffold (tested-here)

```sh
cargo run --offline --locked -p nexa-ui --example gen_android_app -- /tmp/nexa-app
```

Observed 2026-12-26 (exit 0): writes a Gradle project —

```
/tmp/nexa-app/settings.gradle.kts, build.gradle.kts, gradle.properties
/tmp/nexa-app/app/build.gradle.kts
/tmp/nexa-app/app/src/main/AndroidManifest.xml
/tmp/nexa-app/app/src/main/java/dev/nexa/app/NexaActivity.java
/tmp/nexa-app/app/src/main/java/dev/nexa/app/NexaCanvasRenderer.java
/tmp/nexa-app/app/src/main/java/dev/nexa/app/NexaCanvasView.java
/tmp/nexa-app/app/src/main/java/dev/nexa/app/Api31GlyphRenderer.java
/tmp/nexa-app/app/src/main/assets/fonts/*.ttf   (12 bundled fonts)
```

The scaffold targets **API 35**, declares the `INTERNET` permission, and
uses debug-only signing. It is the same generator CI runs.

**What the generator does *not* do:** it does not compile the Rust side,
does not install an SDK, and does not run anything.

## 2. Cross-compile the native library (CI-only)

CI installs Rust 1.97.0 with the `aarch64-linux-android` and
`x86_64-linux-android` targets plus the Android SDK/NDK (r28+), then:

```sh
cargo build --release --target x86_64-linux-android -p nexa-ui-android
```

**Not executed in this sandbox** — the PyPI-provided toolchain used here
ships the host target only, and there is no NDK. Running this outside CI is
**unverified**; the CI job
(`.github/workflows/android-9g.yml`, `Build Nexa UI for Android (API 35+, NDK r28+)`)
is the reference implementation.

## 3. Assemble the APK (CI-only)

Gradle assembles the debug APK (`assembleDebug`) and uploads it as the
`nexa-verify-apk` artifact. **No signed release APK exists** — signing is
debug-only by policy, and no publication is authorized anywhere in Phase 12
(PD-1, PD-6).

## 4. Run on emulators (CI-only)

`android-9g.yml` boots API 26/30/31/35 x86_64 emulators, installs the APK,
launches it, and asserts: layout invariants, canvas pixels, semantics
tree, and a dispatched `Enter` `on_click` (`outcome=dispatched` asserted,
never relaxed). API 26/30 assert the **shaped-text-unsupported** boundary
honestly instead of failing.

Observed at the 12G head: 6/6 jobs green on two heads; **one** API 35
input-job flake at `dcb8123` (injected-keystroke focus race; app-side
assertions passed; recorded as **A-12G-07** with the exact required change
— wait for `NEXA_UI_OK` + `dumpsys window` focus check before injecting
Enter, bounded retry, never relax the assertion). The flake is not fixed;
it is documented. Emulator evidence is not device evidence.

## 5. If you still want to try locally (unverified path)

1. Install Android Studio (SDK 35, NDK r28+), JDK 17, Gradle 8.10.2.
2. `rustup target add x86_64-linux-android aarch64-linux-android`
3. Run the generator (§1), then `./gradlew :app:assembleDebug` inside the
   output directory (CI does exactly this).
4. Boot any API 31+ x86_64 emulator, `adb install -r` the APK, launch and
   inspect with `adb logcat | grep -E "NEXA_(UI|PIXEL|INPUT)_OK"`.

None of this was run in the Phase 12 sandbox (no KVM; `adb` absent). Treat
step 5 as a sketch, not a recipe; the CI workflow is the recipe that has
ever worked.

## 6. Non-claims (binding)

- No physical-device verification of any kind (PD-9).
- No TalkBack, no on-device RTL/CJK rendering, no 60/90/120 Hz frame-time
  measurement, no memory/startup numbers on hardware.
- No iOS, no desktop native renderer, no signed release APK.
- The Android *compiler target* row in `nexa targets` stays `planned`; the
  emulator-verified path is the `nxr-mobile` Canvas renderer only — those
  are deliberately different claims (see the 12G report §5.2).

## See also

- `reports/PHASE_12_12G_REPORT.md` §7 (Android evidence), §7.4 (A-12G-07)
- `docs/release/UI_CAPABILITY_INVENTORY.md` (UI limits, owners, fail-closed behaviour)
- `docs/ui/IOS_AND_OTHER_PLATFORMS.md` (the honest boundary for everything not listed above)
- `docs/release/SUPPORTED_FEATURES.md` (what the source-only RC claims)
