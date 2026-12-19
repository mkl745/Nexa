# Mobile Application MVP (Phase 09 9I)

This sample demonstrates the Phase 09 MVP 4 mobile app architecture over the
shared pure-Rust `nexa-ui` runtime (9B–9G):

- **Multi-screen navigation (9F):** `home` → `detail` → `form` using
  `NavStack` (`push`, `pop`, `back`, `replace`) with `RouteId`-scoped state
  preservation.
- **State updates, lists, forms/input (9B/9D):** `Column` list of items,
  `Button` interactions via `hit_test` + `dispatch_input`, and `TextField`
  input placeholder/native slot.
- **Network request (honest boundary):** Per `reports/PHASE_09_9B6B_REPORT.md`,
  every Nexa-source `await` currently completes on its first poll (no
  Nexa-level pending future). The sample models `loading → ready` and
  `loading → error` transitions via an explicit injected-completion fixture
  rather than faking a suspending socket.
- **Accessibility basics (9E):** `build_semantics` verifies roles, labels,
  root-anchor `container` wrapper, and focus traversal skipping disabled
  buttons.
- **Android integration (9G):** `map_activity_event` and
  `generate_android_manifest` / `generate_app_build_gradle` produce the
  Android project scaffold with `INTERNET` permission and CI-secret-only
  signing. Actual Android SDK/NDK compilation runs in
  `.github/workflows/android-9g.yml` (no local SDK/NDK in the Arena sandbox).

## Nexa-native vs Android tooling

| Capability | Layer |
|---|---|
| State, hooks, event dispatch | Nexa-native (`nexa-ui` 9B) |
| Layout geometry (`LU`) | Nexa-native (`nexa-ui::layout` 9C) |
| Scene, display list, hit-testing | Nexa-native (`nexa-ui::render` 9D) |
| Text shaping, themes, semantics IR | Nexa-native (`nexa-ui::{text,graphics,a11y}` 9E) |
| Navigation stack, transitions, timing | Nexa-native (`nexa-ui::nav` 9F) |
| Manifest, Gradle, ABI packaging, signing | Android tooling (9G CI workflow) |

## Running locally

```bash
cargo test -p nexa-ui --test mobile_mvp_9i --offline
```
