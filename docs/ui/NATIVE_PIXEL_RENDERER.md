# Native Android Pixel Renderer Design

- **Status:** Accepted as the implementation authority for Phase 10.5i only under ADR-0035. No rasterizer code or APK verification was added in Phase 10.5a.
- **Date:** 2026-12-19
- **Related:** `docs/ui/RENDERING_ARCHITECTURE.md`; `docs/ui/GRAPHICS_TYPOGRAPHY.md`; `docs/ui/IOS_AND_OTHER_PLATFORMS.md`; `docs/ui/STATE_MODEL.md`; ADR-0008; ADR-0025; `docs/decisions/ADR-0026-runtime-theme-tokens-no-source-style-syntax.md`; ADR-0035; `reports/PHASE_09_9G_VERIFY_REPORT.md`.
- **Goal:** Rasterize the existing resolved Nexa display list into pixels on Android, with a deterministic verification path for MVP 4 visual claims.

> This is a design proposal. It does not change the rendering contract, implement Android code, change `minSdk`, or assert pixel parity with native interactive controls.

## 1. Why a native pixel renderer is needed

The Android verification application currently runs the Nexa compile/scene/layout/display-list pipeline and reports `NEXA_UI_OK` counts, but it presents the marker in a `TextView`; it does not draw the display list. Thus pipeline execution is verified, not visual output. MVP 4 needs an Android pixel-rendering path that can display and capture the output of the same framework-owned display-list commands.

The renderer is an independent UI workstream, parallel to the prioritized Core soundness debt. It is required for MVP 4 pixel verification and UI-fidelity claims, but does not gate read-only compiler/Phase 11 planning and does not authorize semantic editing or agent writes.

## 2. Goals and explicit non-goals

### Goals

- Consume the existing `DisplayList` and resolved scene/layout output without re-running layout or native-widget measurement in the rasterizer.
- Draw the framework-owned geometry and shaped text commands into a deterministic Android `Canvas`/bitmap surface.
- Preserve command order, clipping, logical-pixel geometry, opacity, and supported paint semantics.
- Support software bitmap capture for tests and a `View`-backed on-screen presentation path.
- Report unsupported commands clearly rather than silently omitting or approximating them.
- Keep the existing Android minSdk policy explicit. Under the recommended initial policy, retain minSdk 26, isolate/guard API 31 glyph drawing, and report shaped text unsupported below API 31; a glyph-preserving fallback or reviewed minSdk increase is required only if full pixel verification below API 31 is a product requirement.

### Non-goals

- Replacing Android `TextView`, buttons, text inputs, platform accessibility, input, focus, or interactive control behavior with a universal pixel surface.
- Claiming cross-platform or native-control pixel parity. ADR-0008 intentionally chooses a hybrid strategy and disclaims universal parity.
- Implementing shaping, font fallback, text segmentation, style resolution, scene diffing, layout, hit-testing, accessibility, image/vector command families, or a new UI toolkit inside this renderer.
- Changing the DisplayList or Scene ABI as part of the first implementation. Any contract extension (including text role or glyph metadata) requires its own design review.
- Using screenshot comparison as a substitute for ownership, semantics, layout, or accessibility tests.

## 3. Current command and text contract

The `DisplayList` is ordered and resolved: it carries logical-unit bounds, clip push/pop, fill rectangles, text, native-leaf markers, focus rings, and diagnostic/unsupported categories. Scene/renderer code owns building it; the platform backend owns pixels. Geometry is already expressed in logical units; native control rectangles still belong to the host platform.

Text arrives as shaped lines/runs, not a string to shape again. Runs include glyph IDs, per-glyph offsets, face indices, font size/metrics, line and baseline positions, and advance information. Bundled font-face bytes and IDs are available through the typography layer. The Android backend should load those exact faces and draw the supplied positioned glyphs; it must not call `drawText` on the original source string, re-shape, or infer glyph IDs from Unicode codepoints.

There is a paint/token input boundary to preserve in the first implementation:

- `Scene` carries optional text-role metadata; current display-list text commands do not. Display-list generation drops that role but emits a glyph `paint: TokenId` on `DrawText`.
- Ordinary `Content::Text` emits `node.paint`, or the `ON_SURFACE` token when paint is absent.
- `Content::Label` emits `node.paint` for its background fill and hardcodes glyph paint to the `ON_PRIMARY` token.
- A display-list `TokenId` is an identity, **not** an `Rgba8` color. The selected host `Theme` table is not part of `Scene` or `DisplayList`; `Theme::color(&TokenId)` is the canonical token-to-color lookup. The renderer frame input must therefore include the same host-selected `Theme` (or an equivalent canonical token-to-`Rgba8` snapshot) alongside the `DisplayList`, and captures must record the theme identity/palette digest.
- The Android backend must resolve the emitted token through that theme input. It must not substitute `Scene` text-role metadata after list construction, use Android theme attributes, or reinterpret the label background token as its glyph token. Unknown tokens are hard diagnostics. If a future requirement needs the Android backend to decide text roles rather than honor the emitted token, propose an additive DisplayList/Theme contract change first; do not invent a role-to-color mapping in Android.

Documented limitations also include incomplete/placeholder shaping and metrics behavior in the current text stack. The rasterizer can verify the supplied display list faithfully; it cannot establish typographic correctness beyond what the shaped-run producer supplies.

## 4. Proposed architecture

### 4.1 Pipeline boundary

```text
Nexa source / UI program
        ↓ existing compile + scene + layout + style resolution
Resolved Scene + DisplayList + host-selected Theme/color table + ShapedText/font catalog
        ↓ JNI/direct Rust-to-C/Android application binding (choose existing bridge)
NexaCanvasRenderer (Android backend)
        ├── Android View draw(Canvas)       (on-screen verify app)
        └── Bitmap/Canvas render-to-bitmap (headless capture tests)
```

Use the existing Android application bridge and generated project pattern where practical. Keep the Rust display-list data as the source of truth. The Android layer should receive a compact immutable frame snapshot; do not duplicate the layout or theme engine in Java/Kotlin. Resolve the exact bridge and ownership/lifetime in implementation planning; this document does not assume a JNI API that repository code has not established.

Split backend code into:

1. **Frame validation:** validate command balance, run/glyph lengths, face-index bounds, finite numeric values, supported alpha/color formats, and that every referenced paint `TokenId` resolves in the supplied Theme/color table. Record or validate the selected theme identity/digest. Return structured diagnostics.
2. **Resource registry:** cache immutable Android `Font`/`Paint`/typeface objects by stable face identity and scale-sensitive raster state. Tie caches to renderer/context lifetime; avoid leaking `Activity` references.
3. **Command dispatcher:** visit display-list commands in order and map each supported command to a small Android Canvas operation.
4. **Pixel target:** support both a software `Bitmap` for tests/capture and a `View` Canvas for the verify application. The same dispatcher must render both.
5. **Diagnostics:** count commands by kind and fail verification on an unhandled visible command; log marker/capture metadata without replacing the rendered content.

### 4.2 Initial command support

| Display-list item | Initial Android mapping | Required behavior |
|---|---|---|
| Fill rect / background | `Canvas.drawRect` with `Paint` | Preserve order and resolved ARGB/alpha; use logical coordinates scaled to device pixels. |
| Clip push/pop | `Canvas.save`, clip operation, `Canvas.restoreToCount` | Validate balanced nesting; clip only commands inside its scope. |
| Shaped text line/run | API 31+ `Canvas.drawGlyphs` with glyph IDs, glyph positions, resolved `Font`, and `Paint` | Preserve face index, per-glyph positions, baseline, font size/scale and color. Preflight glyph arrays and use the exact bundled font data. |
| Focus ring | Rect/path stroke from resolved paint and width | Keep overlay order; do not turn this into an Android focus/accessibility implementation. |
| Native leaf / platform-owned node | Explicit placeholder or unsupported diagnostic in pixel-only capture | Never pretend a platform widget has been rasterized. Native interactive view rendering remains the host's responsibility. |
| Unknown command / image / vector / unsupported blend | Structured unsupported result | Verification fails visibly (or a caller explicitly opts into diagnostic placeholders); never silently drops content. |

The first supported subset should be small and honest. Incrementally expand images, gradients, strokes, transforms, blend modes, and filters only after command semantics and pixel tests exist.

## 5. Android font and minSdk decision

The inspected AOSP public API snapshots list `Canvas.drawGlyphs(...)` in Android 12/API 31 and Android 15/API 35, but not in Android 11/API 30. `android.graphics.fonts.Font.Builder` is listed in all three inspected snapshots, including API 30. Thus the evidence points to an API 31 floor for the proposed Canvas glyph primitive, not for `Font.Builder`. The Android project generator currently defaults `minSdk = 26`. These source snapshots are **API-signature evidence only**: they are not Android SDK stub compilation, Gradle/D8 verification, emulator evidence, or proof of runtime behavior.

### Recommended initial support policy

For the first MVP 4 renderer slice, preserve the generated app's `minSdk = 26` and use an isolated API 31+ glyph helper guarded by `Build.VERSION.SDK_INT >= 31`. On API 26–30, keep the host app's existing support claim only if actual builds/runs validate it, but fail closed when a display list contains shaped text (for example, `UnsupportedTextGlyphAPI`) and do **not** report full pixel verification. Non-text Canvas commands may still be rendered and captured with an explicit incomplete-frame diagnostic. Do not substitute `drawText(String)` for the supplied glyph runs.

Under this initial policy, the renderer's full shaped-text pixel-verification claim is API 31+ only. If MVP 4 product requirements require full pixel verification on API 29/30, stop before implementation until a glyph-preserving fallback is selected and validated, or explicitly revise the renderer/app minSdk in the product support matrix. This is a design recommendation, not proof that guarded API 31 references compile or run on API 26–30.

Do not land unguarded references to API 31-only classes/methods while retaining a declared minSdk 26. If the support requirement changes, implementation may instead choose one of these alternatives:

1. **Keep minSdk 26; API 31 fast path plus fallback.** Guard all API 31 class loading and calls behind `Build.VERSION.SDK_INT >= 31` and an isolated API-specific helper. Provide an API 26–30 fallback that preserves glyph IDs and positions, e.g. a validated native Skia/NDK path with the same font bytes, or another API-26-compatible glyph primitive. `drawText(String)` is not a correct fallback because it re-shapes and cannot represent the supplied glyph IDs/positions. If an exact fallback is not available, the renderer must report text unsupported on that API range and the app must not claim pixel verification there.
2. **Raise minSdk to 31 for pixel-renderer builds.** Treat it as a product support decision. Update generated project configuration, documentation, CI/device coverage, and install expectations together; do not silently change the default in this design.
3. **Adopt a separately evaluated native rasterizer dependency.** Evaluate binary size, licensing, ABI coverage, font compatibility, reproducible build behavior, security updates, and pixel determinism before selecting it. This option still needs actual Android builds and runtime tests at every claimed API level.

Before implementation sign-off, compile against the actual `compileSdk` Android stubs and run Gradle/D8/R8 (as applicable) with the selected `minSdk`; inspect verifier/desugaring behavior and perform device/emulator tests at minSdk, API 30, and API 31+. AOSP source snapshots alone do not close this gate.

## 6. Coordinate, color, and text details

- Treat display-list geometry and positions as logical pixels. Apply one explicit device-density transform at the Canvas boundary; do not mix dp conversion with already-scaled host layout values. Record pixel ratio, bitmap dimensions, and background in every capture.
- Keep one documented rounding policy for bitmap bounds, clip edges, and fractional glyph positions. Do not round each glyph independently before Canvas submission.
- Preserve the display-list's stable command order, including text/background overlap and focus overlays. Clip nesting must not leak state to subsequent commands.
- Resolve every framework `TokenId` through the supplied host-selected `Theme::color` table; convert its canonical `Rgba8` result to Android paint color only at the Canvas boundary. Define alpha compositing and opaque-target behavior; do not infer tokens using Android theme attributes. Record theme identity/palette digest in capture metadata.
- Map bundled face identity to the correct resource bytes and TTC index/face index. Validate missing face resources as hard errors. Cache fonts by face and variation/weight state.
- API 31 `drawGlyphs` consumes glyph IDs, positions, a `Font`, and `Paint`; adapt the project's shaped-run data explicitly, including baseline and scale, rather than assuming its offsets already match Canvas coordinates.
- If shaped-run font size, color, text role, or baseline cannot be reconstructed from the existing serialized command, stop and propose a data-contract change. Renderer-only guesses are forbidden.

## 7. Verification design

### 7.1 Unit and command-contract checks

- Unit-test command-to-Canvas mapping with a recording/fake dispatcher: order, save/clip/restore balance, paint resolution, finite coordinates, unsupported-command diagnostics, face lookup, and run/glyph cardinalities.
- Verify layout remains unchanged by the Android backend and that two backends receive the same DisplayList input.
- Build a small fixture that includes a named built-in Theme, background/fill, ordinary text, a label (background and glyph tokens independently asserted), clipping, a focus ring, fractional positions, and at least two bundled faces. Assert `TokenId` → `Rgba8` resolution and fail on an unknown token.

### 7.2 Pixel tests

- Render deterministic fixtures to an explicitly sized ARGB bitmap at fixed density, scale, font-face catalog, and background.
- Compare exact pixels for solid geometry and stable supported command subsets. Use a documented bounded tolerance only for known rasterizer/antialias variance in text; report per-pixel/channel error, not a single unexplained pass/fail score.
- Keep text baselines/positions and command-level values as golden assertions alongside screenshots so a screenshot alone cannot hide incorrect shaping inputs.
- Exercise save/restore, clipping, empty display lists, zero-size targets, transparent fills, malformed lists, and unsupported native leaves.
- Run API-specific tests for the chosen glyph path and fallback at the minimum supported API, API 30, and API 31+ (or update the declared minSdk and supported-device matrix if option 2 is chosen).

### 7.3 MVP 4 verification app

Replace the marker-only `TextView` body with a surface that draws the actual renderer output. Keep `NEXA_UI_OK` in Logcat and expose diagnostic counts separately; a visible marker may be an overlay only if it does not obscure the rendered frame. The verify harness must capture the bitmap, record display-list hash/configuration, and fail if any required visible command is unhandled.

This is pixel-path verification, not proof of cross-platform pixel parity, native widget equivalence, accessibility, interaction behavior, or complete MVP 4 scope.

## 8. Rollout and dependencies

1. Resolve the text paint/role and shaped-run data sufficiency audit against the actual DisplayList command variant. If insufficient, make an additive contract proposal first.
2. Decide API 26–30 support versus minSdk 31; validate with SDK artifacts/Gradle and representative emulator/device runs.
3. Add the renderer backend and software capture path behind the existing verify application boundary.
4. Implement the supported command subset and fail-closed diagnostics.
5. Replace marker-only visual output; add deterministic fixtures and API-specific tests.
6. Expand command support only with explicit semantics and regression fixtures.

The renderer may be developed in parallel with Core-debt work because it consumes the display-list boundary and does not rely on enabling user-authored semantic edits. It must not expand Phase 11 source-editing or agent-write scope.

## 9. Risks and decisions required before implementation

- **Text/paint contract completeness:** `DrawText` carries a `TokenId`, not an `Rgba8` color, and neither Scene nor DisplayList carries the selected host Theme. Include/resolve the canonical Theme table in the renderer frame input; scene role is not present in display-list text, and ordinary text/labels emit different tokens. Confirm all shaped-font data is also available.
- **API-floor mismatch:** the default minSdk 26 predates inspected public glyph APIs. Choose and verify a fallback or revise the support floor explicitly.
- **Font equivalence:** verify the Android `Font` built from bundled bytes/TTC face matches the shaped producer's face identity and metrics; system fallback must not silently substitute.
- **Density and antialias drift:** fix capture density and tolerance policy; never claim universal native pixel parity.
- **Native-leaf honesty:** a Canvas-only output cannot represent interactive platform controls unless the host composes them separately. Keep native-leaf holes visible in diagnostics.
- **Bridge ownership:** the exact Rust-to-Android binding and frame-buffer lifetime are not settled by this design. Use the existing project integration pattern and review copying/borrowing before allocating large frames.

## 10. Acceptance state

**Accepted for Phase 10.5i only under ADR-0035; no renderer implementation or Android compatibility verification was performed in Phase 10.5a.** MVP 4 pixel verification remains unimplemented until the selected API-floor strategy is built and exercised on the claimed Android versions, all required visible commands are rendered or explicitly excluded, and deterministic capture tests pass.

## 10. Additive DisplayList v2 consumption (ADR-0052, 2026-12-26)

The additive v2 (`list_version == 2`) extends §3 with four commands only; the
first-implementation exclusions above still hold.

| DisplayList v2 command | Android Canvas packet (additive) | Java dispatcher behavior |
|---|---|---|
| `PushTransform { node, offset_x_lu, offset_y_lu }` | `push_transform { node, dx_px, dy_px }` | `canvas.save()` + `translate(dx_px, dy_px)`; innermost-`node` LIFO balanced |
| `PopTransform { node }` | `pop_transform { node }` | `restoreToCount(saved)` with matching node |
| `PushOpacity { node, opacity_permille }` | `push_opacity { node, opacity_permille }` | `saveLayerAlpha(null, round(permille·255/1000), ALL_SAVE_FLAG)`; permille must be `≤ 1000` |
| `PopOpacity { node }` | `pop_opacity { node }` | `restoreToCount(saved)` with matching node |

Composition rules (NA §5.2; paint order pass): push paints the exiting layer
first, pop paints the entering layer first. Opacity scopes multiply in
permille (`floor(parent×child/1000)`). Transforms apply to everything in
scope, including clips. `PresentNativeLeaf` rect is translated by the Rust
backend before the `native_slot` op is emitted (native views are not
canvas-translated); the slot remains host-positioned, never resized.

Capsule counts in the packet gain `transform_ops`/`opacity_ops` and a
`list_version` field; legacy keys are unchanged and `schema` stays
`nexa.android.canvas-frame/1`. A `list_version` other than `1` or `2` fails
closed (`android_display_list_version`). End-of-frame balance is asserted for
all three stacks (clip / transform / opacity). The Java dispatcher validates
additive counts when present (`expected.optInt("transform_ops", 0)`), keeping
the parity check additive; v1 packets (counts absent or `0`) validate
unchanged. Animated transition Choreographer frame pump is NOT wired by this
change (host pump). iOS is not claimed.
