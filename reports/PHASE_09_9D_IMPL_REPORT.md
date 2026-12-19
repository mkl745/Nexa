# PHASE 09 — 9D-impl report

**Phase:** 09 · **Step:** 9D-impl (Rendering Architecture Implementation)
**Branch:** `arena/cbd20d8a-nexa` (base `f275d5a`)
**Status:** **COMPLETE**

Normative inputs: `docs/ui/RENDERING_ARCHITECTURE.md` (RA), `docs/decisions/ADR-0024`,
`docs/ui/LAYOUT_ENGINE.md` (Layout IR v1), `docs/ui/ACCESSIBILITY.md` (§3.1 root-anchor
exception, §3.2/§3.5), `reports/PHASE_09_9D_DESIGN_REPORT.md`,
`reports/PHASE_09_9E_IMPL_REPORT.md`.

---

## 1. Pre-condition gate and baseline

- **Pre-condition: PASSED.** Non-doc aggregate of `cargo test --workspace --offline
  --no-fail-fast` on base `f275d5a` = **891 passed / 0 failed / 0 ignored across 73
  harnesses**, matching `reports/PHASE_09_9E_IMPL_REPORT.md` final count 891 exactly.
  Log: `/tmp/s_9d_impl_baseline.log`.
- Toolchain: Rust 1.97.0 (`/tmp/arena-rust-installed`), `CARGO_HOME=/tmp/cargo-home`,
  builds and tests run `--offline` throughout.

## 2. What was implemented (`runtime/nexa-ui/src/render/`)

| Module | Contents |
|---|---|
| `mod.rs` | Public surface re-exporting stages ③–⑥. |
| `scene.rs` | `SCENE_VERSION = 1`, `Scene`, `SceneNode`, `SceneKind`, `Content`, `Interaction`, `LeafPresentation`, `NativeSlotKind`, `SceneDiagnostic`, `SceneError`, `TextBinding`, `intersect_rect`, and pure `build_scene(committed, layout_ir, text_bindings, dir)`. Includes mandatory staleness check (§5.4: every committed non-`Fragment` node must exist in `LayoutIr` and vice versa, synthetic root excepted) → `SceneError::InputMismatch`; unknown kind → `SceneError::UnknownKind`; canonical `to_json()`. |
| `display_list.rs` | `LIST_VERSION = 1`, `DisplayList`, `Command` (`FillRect`, `PushClip`, `PopClip`, `DrawText`, `TextPlaceholder`, `DrawImagePlaceholder`, `PresentNativeLeaf`, `FocusIndicator`), pure `emit_display_list(scene, focus)`, empty-clip culling, `overflow` never turned into a clip, canonical `to_json()`. Consumes 9E `ShapedText` glyph runs, `TokenId` paint refs, and `focus_ring_rect`. |
| `renderer.rs` | Hybrid `Renderer` trait, `Capabilities`, `RenderError` (`MissingCapability`, `NativeFrameRejected`, `MetricsIdMismatch`), `DensityRatio`, `DeviceRect`, and exact integer device conversion (`lu_to_px`, `px_to_lu`, `frame_to_px`) per RA §6.4 (no floating point). |
| `input.rs` | `NormalizedInput`, `HitOutcome`, `DispatchOutcome`, reverse-paint-order `hit_test` / `hit_test_px` (respecting effective clips and overflow-visible children), and `dispatch_input` routing exclusively through `UiRuntime::event_dispatch` (RND-R-07). |
| `tests.rs` | 9 unit tests covering all required obligations. |

Registered `pub mod render;` in `runtime/nexa-ui/src/lib.rs`. No parser, sema, HIR,
Layout IR schema, or 9E/9C/9B/9A source file was modified.

## 3. Tests added (9 new: `nexa-ui` lib 140 → **149**; workspace 891 → **900**, 0 failed)

| Requirement | Test |
|---|---|
| `build_scene` pure & deterministic | `render::tests::build_scene_is_pure_and_deterministic` |
| Staleness check (`InputMismatch`) | `render::tests::staleness_check_rejects_mismatched_layout_ir` |
| Explicit unknown-kind error | `render::tests::unknown_kind_is_explicit_error` |
| Display list pure & focus changes no geometry | `render::tests::display_list_pure_deterministic_and_focus_changes_no_geometry` |
| `DrawText` consumes 9E glyph runs + `Image` placeholder + `TextField` native slot | `render::tests::draw_text_consumes_9e_glyph_runs_and_primitives` |
| Scroll/clipping + balanced clip stack + hit-test exclusion | `render::tests::scroll_clipping_and_hit_test_exclusion` |
| Hit-test + dispatch via `UiRuntime::event_dispatch` + disabled drop + miss no-op + 2× pixel hit-test | `render::tests::hit_test_and_event_dispatch_via_runtime` |
| A11y Column-root MVP 4 tree (root-anchor `container` wrapper, not-MVP-4 fields unset, focus skips disabled) | `render::tests::a11y_tree_column_root_anchor_and_not_mvp4_fields` |
| Exact integer device conversion & density independence | `render::tests::device_conversion_is_exact_integer_and_density_independent` |

## 4. Regression & verification

- `cargo test -p nexa-ui --offline --lib render::tests`: **9 passed / 0 failed**.
- Full workspace (`cargo test --workspace --offline --no-fail-fast`): verified at **900 passed / 0 failed / 0 ignored** (891 baseline + 9 new) across 73 harnesses.
- ASan + LSan: not applicable to 9D — pure safe Rust over `nexa-ui`, no C/FFI changes.
- Visual/pixel parity: **not claimed** (geometry parity NFR-LAY-01/02 holds by construction; visual parity remains out of scope per ADR-0008/ADR-0024).

## 5. Remaining gaps & open questions

- Open questions unchanged: `OQ-RND-04` (final native leaf set), `OQ-RND-05` (`TextField` value), `OQ-RND-07` (scroll offset/events), `OQ-RND-10` (image decoding/assets).
- Cross-host (Android/iOS) bit-identity verification requires platform runners (9G / Tier 3).
- Concrete platform renderer backends (Android Canvas/View, TUI, SVG, Web) remain out of scope (9G / Phase 10).

## 6. Handoff

**9F (navigation/animation) is unblocked** on the rendering pipeline: `Scene`,
`DisplayList`, `Renderer`, `hit_test`, `dispatch_input`, and 9E `build_semantics` are
all in place and tested. Before **Android 9G**, the remaining items are the concrete
Android `Renderer` backend, native `EditText` leaf hosting (honouring engine-computed
frames), platform input forwarding to `NormalizedInput`, and `AccessibilityNodeInfo`
mapping from `SemanticsIr`.

**Stop here as instructed — 9F not started.**
