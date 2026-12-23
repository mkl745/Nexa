# ADR-0035: Add a Native Android Pixel Renderer as an Independent Workstream

- **Status:** Accepted for Phase 10.5i only
- **Date:** 2026-12-19
- **Decision owners:** UI/rendering maintainers
- **Related:** ADR-0008 (hybrid native/custom rendering); `docs/ui/NATIVE_PIXEL_RENDERER.md`; `docs/ui/RENDERING_ARCHITECTURE.md`; `reports/PHASE_09_9G_VERIFY_REPORT.md`; MVP 4.

## Phase 10.5i acceptance scope

This ADR is accepted only to authorize the Android native pixel-renderer workstream in Phase 10.5i. The backend and semantics remain exactly those specified below and in `docs/ui/NATIVE_PIXEL_RENDERER.md`: Android `Canvas` rendering to a software `Bitmap` and an on-screen surface; the initial supported subset is fills, balanced clips, shaped glyph runs, and focus rings; the host-selected `Theme` resolves emitted `TokenId`s; native leaves remain host-owned and explicitly excluded from bitmap pixels; unsupported visible commands fail closed. The recommended initial API policy is retained: `minSdk = 26`, an isolated/guarded API 31+ glyph path, and no full shaped-text pixel-verification claim on API 26–30.

No change to the 9C Layout IR, 9D Scene/DisplayList v1, renderer interface, or Android ABI is authorized by this acceptance. No frozen-stage changes are authorized; parser/sema/HIR remain frozen. This acceptance does not resolve 9F `OQ-ANI-03` or authorize DisplayList transform/opacity commands, a minSdk increase, a glyph fallback, or another rendering platform/backend.

## Context

The current Android verification app runs the Nexa pipeline and reports a marker, but displays the marker in a `TextView`; it does not rasterize the Nexa display list. The UI renderer contract is abstract, while `DisplayList` contains resolved geometry and text commands and shaped runs contain glyph IDs/positions. MVP 4 requires pixel verification before visual-fidelity claims can be evidenced.

ADR-0008 chooses a hybrid architecture: use platform-native interactive controls where they provide behavior and accessibility, and framework-owned drawing where appropriate. It explicitly does not promise universal pixel parity. The native pixel renderer must therefore add visual verification without replacing native input/accessibility or pretending native leaves have been rasterized.

There are two unresolved input-contract issues. First, `Scene` has optional `TextRole` metadata but the display-list text command does not preserve it; `DrawText` carries a paint `TokenId`, not a resolved `Rgba8` color, and the selected host `Theme` table is not part of Scene or DisplayList. Ordinary text emits node paint or `ON_SURFACE`; label node paint is its background and label glyph paint is hardcoded to `ON_PRIMARY`. The renderer must receive the host-selected theme table and resolve the emitted token through the existing theme lookup rather than infer roles or use Android theme attributes. Second, the generated Android project defaults to minSdk 26. The inspected AOSP API snapshots list `Canvas.drawGlyphs` in Android 12/API 31 and Android 15/API 35, but not Android 11/API 30; `Font.Builder` is listed in all three. This is API-signature evidence only, not SDK/build/runtime compatibility evidence.

## Decision

Design and implement a native Android pixel-rendering backend as a **separate, parallel UI workstream**. It consumes the existing resolved `DisplayList` and shaped-font data and renders the supported command subset through Android Canvas into both a software bitmap for deterministic capture and an on-screen verify surface. It does not require semantic editing, agent writes, or the Core-debt fixes, and it does not gate read-only Phase 11 planning. It is required for MVP 4 pixel verification and UI-fidelity claims.

Before implementation:

1. Audit the actual DisplayList plus frame-input payload for the `DrawText` paint `TokenId`, host-selected Theme color table, face identity, font size, baseline, glyph positions, and all other required data. Resolve the token with the existing Theme lookup; do not infer token color in Android from a Scene field lost during display-list construction. If the bridge cannot deliver the Theme table, propose an additive frame-input contract before implementation.
2. **Recommended initial support policy:** preserve the generated app's minSdk 26, isolate/guard the API 31+ `Canvas.drawGlyphs` helper, and limit full shaped-text pixel-verification claims to API 31+. On API 26–30, fail closed with an explicit unsupported-text diagnostic and do not claim full pixel verification. If product requirements need full pixel output on API 29/30, stop before implementation and choose/validate a glyph-preserving fallback or make a separately reviewed minSdk change. AOSP source snapshots alone do not establish compatibility.
3. Validate the declared support floor and the guarded code against actual Android SDK stubs, Gradle/D8/R8 as appropriate, and runtime tests at minSdk, API 30, and API 31+ (or revise the support matrix if minSdk changes).
4. Fail visibly on unsupported visible display-list commands; retain the `NEXA_UI_OK` marker as diagnostics, not as replacement for the rendered frame.

The initial rasterizer supports resolved fills, clips, shaped glyph runs, and focus rings. Native leaves remain explicit placeholders/diagnostics; platform-native interactive controls stay under the host application. Pixel tests use fixed bitmap dimensions/density/font data and documented text tolerance, and preserve command-level assertions alongside screenshots.

## Consequences

### Positive

- MVP 4 gains a direct pixel-verification path instead of treating pipeline marker output as a visual test.
- The same Canvas dispatcher can support deterministic bitmap captures and on-screen previews.
- Layout, shaping, theme resolution, and native interactivity stay in their existing owners.
- Renderer limitations are explicit: unsupported commands and native leaves cannot silently disappear or be misrepresented.
- The project can progress in parallel with Core ownership work without conflating rendering evidence and memory-safety gates.

### Costs and limitations

- Under the recommended initial policy, the app keeps minSdk 26 but full shaped-text pixel verification is limited to API 31+; API 26–30 must surface an explicit unsupported-text result. Extending full pixel verification below API 31 requires a validated glyph-preserving fallback or a separately reviewed minSdk change.
- Current text-role propagation may be incomplete. DisplayList contract work may be needed before a correct pixel renderer can render all text roles.
- Pixel comparisons vary with rasterizer, antialias, and density; captures must fix environment inputs and document tolerance.
- Canvas output does not establish accessibility, interactive controls, native-leaf pixels, or cross-platform parity.

## Rejected alternatives

- **Treat the verify marker as pixel verification.** Rejected because it verifies pipeline counts, not rendered Nexa pixels.
- **Use `drawText` on source strings as the shaped-text path.** Rejected because it reshapes text and cannot preserve supplied glyph IDs and positions.
- **Call API 31 glyph methods unguarded and keep minSdk 26.** Rejected because the inspected public API evidence indicates a floor mismatch; actual SDK compatibility is unverified.
- **Infer text role/paint in the Android backend.** Rejected because ordinary text and labels have different paint/background rules and the display list is the renderer boundary.
- **Replace all native controls with pixels or claim universal pixel parity.** Rejected by the existing hybrid rendering decision and scope.
- **Make the renderer a prerequisite for all Phase 11 work.** Rejected because only MVP 4 pixel verification/fidelity evidence depends on it; read-only work is independent.

## Verification / review gate

The ADR's proposed workstream is not considered implemented until the chosen API-floor strategy is verified with real Android SDK artifacts and devices/emulators, required display-list commands are rendered or explicitly excluded, deterministic bitmap tests pass, and the verify app displays/captures the actual renderer output. Record exact compileSdk/minSdk, Android versions, command coverage, font source, density, tolerance, and unsupported commands. No Android SDK build or compatibility check was performed for this ADR.

## Follow-up

Use `docs/ui/NATIVE_PIXEL_RENDERER.md` as the design and rollout checklist. Revisit this ADR if the DisplayList contract, minSdk policy, or hybrid rendering boundary changes.
