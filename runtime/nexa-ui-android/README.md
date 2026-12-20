# nexa-ui-android — native verify bridge (Phase 09 9G-verify)

This crate is the FFI boundary of the Nexa UI Android verify app. It links as a
staticlib into `libnexa_ui_android.so` (together with `jni/jni_bridge.c`,
compiled against the NDK's real `jni.h`) and is packaged into the debug-signed
APK produced from the 9G project generators
(`nexa_ui::android::project` + `cargo run -p nexa-ui --example gen_android_app`).

On app launch, `dev.nexa.app.NexaActivity.verifyNative()` runs
[`verify_app_run`](src/lib.rs) — the **real** `nexa-ui` pipeline end to end:

- 9B composition (`UiRuntime` / contexts / `PropValue` nodes),
- 9E text shaping (`TextPipeline::shape` → `TextBinding` → `DrawText`),
- 9C integer layout (`layout_committed`, LUs, deterministic),
- 9D scene + display list (`build_scene`, `emit_display_list`, A11Y focus),
- 9E semantics IR (`build_semantics`),
- 9F navigation stack (`NavStack` push/back),

and returns the marker `NEXA_UI_OK nodes=… dl_cmds=… text_cmds=… text_lines=…
focus_cmds=… sema_diags=… nav_depth=…`, which the activity logs as
`Log.i("NexaVerify", …)` and CI greps from logcat (with a process-alive check
and a screencap evidence artifact).

**What this does NOT do (documented limitations):** it does not rasterize the
display list to on-screen pixels — the host renderer layer is a Phase 10
concern (`render/renderer.rs` px math exists but no Android surface renderer is
wired). The APK visibly shows the marker text in a `TextView`; the Nexa scene
itself is computed, not displayed.

## Lint exception (documented)

The workspace sets `unsafe_code = "forbid"`; exporting the C symbol
`nexa_ui_verify_run` requires `#[unsafe(no_mangle)]`, which that lint rejects.
`Cargo.toml` therefore scopes an exception to this crate only. The crate has
zero `unsafe { }` blocks and zero raw-pointer dereferences (the one-shot C
string uses safe `CString::into_raw` + `Box::leak`); all raw JNI access lives
in `jni/jni_bridge.c`. See `reports/PHASE_09_9G_VERIFY_REPORT.md`.

## Build (CI does this; see .github/workflows/android-9g.yml)

```sh
cargo build -p nexa-ui-android --release --target x86_64-linux-android
$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android26-clang \
  -shared -fPIC -I$NDK/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/include \
  -o libnexa_ui_android.so jni/jni_bridge.c \
  target/x86_64-linux-android/release/libnexa_ui_android.a -llog -ldl -lm
```

Host tests: `cargo test -p nexa-ui-android`.
