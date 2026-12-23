# nexa-ui-android — Android Canvas renderer (Phase 10.5i)

This crate is the native FFI boundary for the Android verification app. It
links as `libnexa_ui_android.so` with `jni/jni_bridge.c` (compiled against the
NDK's `jni.h`) and is packaged by the existing API 35 emulator workflow.

## Frame pipeline

`NexaActivity.verifyNative()` creates and retains one UI-thread `VerifySession`
for the lifetime of the screen. The Rust side executes the existing pipeline:

- 9B `UiRuntime` composition and committed tree;
- 9E `TextPipeline` shaping and bundled face identities;
- 9C `LayoutIr` and canonical engine frames;
- 9D `Scene`, unchanged `DisplayList` v1, input hit testing and event dispatch;
- 9E `Theme` token resolution, semantics/focus order; and
- 9F navigation smoke path (retained from 9G verification).

`AndroidCanvasRenderer` implements the existing 9D `Renderer` trait. It
validates the ordered command stream, resolves `TokenId`s through the host
selected Theme, converts frames through `frame_to_px`, preserves supplied 9E
glyph IDs/positions and exact face digests, resolves the focus stroke from
`Theme.shape(border_width)`, and emits an immutable
`nexa.android.canvas-frame/1` operation packet. It does not run layout or
reshape the source strings. `TextField` `NativeSlot` frames are explicitly
recorded as host-owned and omitted from the software Bitmap; no field editing,
value ownership, or `on_input` State synchronization is implemented.

`NexaCanvasView` and the software Bitmap capture share the strict Java Canvas
dispatcher. The API 31 glyph method is isolated in `Api31GlyphRenderer`; it
loads the copied 9E font bytes from app assets and checks each SHA-256 against
the face identity in the Rust packet. API 26–30 retain `minSdk = 26`, draw
non-text Canvas commands, report shaped text unsupported, and never use
`drawText(String)` as a shaping substitute. Full shaped-text pixel verification
is API 31+ only.

## Evidence and input

At app launch, the on-device pipeline logs the established
`NEXA_UI_OK nodes=… dl_cmds=…` marker. The software Bitmap capture is saved in
app-private files as `nexa-canvas.png`, alongside the exact frame packet
(`nexa-canvas-frame.json`) and pixel assertions/configuration
(`nexa-canvas-evidence.json`). API 31+ emits `NEXA_PIXEL_OK` only after checking
surface, primary-fill, shaped-glyph, and focus-ring pixels. The workflow pulls
these files into its `nexa-verify-evidence` artifact.

Tap input, Tab/Shift+Tab focus traversal, and Enter/Space activation are
normalized through the existing 9D `hit_test_px`, `next_focus`/`prev_focus`,
`dispatch_input`, and `UiRuntime::event_dispatch` paths. These are the approved
host mappings for this verification surface; pointer gestures beyond a simple
tap and keys/accelerators outside the existing focus/activation mapping remain
unimplemented. Transitions are deferred, and no 9D v2 transform/opacity contract
is introduced.

## Build and test

The generator materializes four Java sources and the ten exact 9E bundled font
assets. CI builds the existing ABIs, assembles the APK, boots API 35 x86_64,
checks the process and `NEXA_UI_OK`/`NEXA_PIXEL_OK` markers, and uploads the PNG,
frame JSON, metadata, screenshot and logcat. Local Rust tests are SDK-free:

```sh
cargo test -p nexa-ui-android
cargo test -p nexa-ui android::tests
```

The local environment used for this work does not include an Android SDK,
Gradle, NDK, adb, emulator, or KVM; no local/device run is claimed. The CI
workflow is configured to build the APK, check full shaped-text pixels and 9D
input on API 31/35, and verify explicit unsupported-text reporting on API 26/30.
This README does not claim a Phase 10.5i CI result or pixel artifact until one
has been observed for the current branch and recorded in a verification report.

## FFI lint boundary

The workspace sets `unsafe_code = "forbid"`; exported C ABI symbols use the
crate-local lint exception required by `#[unsafe(no_mangle)]`. No Rust
`unsafe {}` blocks or raw-pointer dereferences are introduced; raw JNI access
remains in `jni/jni_bridge.c`. Each returned string lives in a UI-thread-local scratch
buffer until the next native call; the C glue immediately copies it into a
Java `String`, so repeated input/render callbacks do not leak result buffers.
