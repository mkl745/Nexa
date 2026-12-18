# Nexa Phase 09 Part 6 Report — 9A.1.5 UI Codegen + Runtime + X-27

## 1. Executive Summary

This session implements the first end-to-end UI compilation path: X-27
profile gating, the UI runtime builtins that §9.3's lowering emits, and C
codegen for the minimal UI subset needed by V-01 (`Toggle`). Sub-task 1
(X-27) is complete and committed: a `core`-profile package containing a
component now passes `nexa check` and fails emission with `E0801`
naming the module and the profile, wired from `Manifest.runtime` through
`CodegenOptions.runtime_profile` to both a HIR gate in the package
pipeline and a MIR backstop in the C backend.

*(Sections for sub-tasks 2–5 are appended by their commits; see §10.)*

## 2. Session Status

PASSED (in progress — sub-tasks 2–5 land in subsequent commits of this
session; this section is updated at session end)

## 3. Toolchain

- rustc version: 1.97.0 (2d8144b78 2026-07-07), provisioned from
  `arena-rust-toolchain[all]==1.97.0` PyPI wheels per the brief's
  Section 0 (built-in installer not used)
- cargo version: 1.97.0 (c980f4866 2026-06-30)
- `CARGO_HOME=/tmp/cargo-home`, all builds/tests `--offline`
- `cargo build --offline -p nexa`: passed
- `cargo test --workspace --lib --tests`:
  - before this session: **576 passed / 0 failed** across 55 test
    binaries (verified before any edit)
  - after sub-task 1: **581 passed / 0 failed** across 55 test binaries
    (+5 new tests)

- Prior state verified (576/0, cleanup5 report): **yes** —
  `reports/PHASE_09_PART5_CLEANUP_REPORT.md`, `docs/ui/UI_LANGUAGE.md`,
  `compiler/nexa-hir/src/lower.rs` all present by file content

## 4. Sub-task 1 — X-27 Profile Gating

- **Manifest.runtime profile field wired to CodegenOptions: yes.**
  `nexa_codegen::RuntimeProfile` (new enum in
  `compiler/nexa-codegen/src/lib.rs`: `core`/`async`/`server`/`mobile`/
  `dev`, with `provides_ui()` — `core` cannot provide `ui` per
  UI_LANGUAGE §1.5; every other profile does for this Phase 09 check).
  `CodegenOptions.runtime_profile` defaults to `Core` (the manifest
  default). `compile_target` reads
  `graph.root_package().manifest.runtime`, maps it by name, and sets
  `cg_opts.runtime_profile`. Artifact metadata now records the actual
  profile (`options.runtime_profile.as_str()`) instead of the hardcoded
  `"nxr-core"`.
- **Emission check logic (two consistent layers):**
  1. **Package pipeline (primary, HIR-based).** New module
     `compiler/nexa-build/src/ui_gate.rs` (`first_ui_reference`) scans
     every lowered HIR function for a `ui` reference: any
     `builtin_fns`-canonical path starting `ui::` (which covers all
     builtin element heads `ui::Text`/`ui::Fragment`/…, published by HIR
     lowering), any `BuiltinFn` path `ui::…`, any builtin call owner in
     {`Context`, `State`, `Handler`, `Key`}, or any nominal type whose
     module path is `ui` in a signature (every component signature
     mentions `ui::Context` and `ui::Node`, so an empty-view component
     cannot slip through). The gate runs for artifact and C emission only
     — after the `--emit hir` / `--emit mir` textual dumps, which stay
     available everywhere per §1.5's "diagnostics, formatting and preview
     work everywhere" carve-out — and returns `E0801` at the earliest
     (file, offset) referencing function.
  2. **C backend (backstop, MIR-based).** `check_supported` in
     `compiler/nexa-codegen-c/src/emit.rs` walks MIR function locals for
     the opaque `ui` ADTs (`Node`, `State`, `Handler`, `Key`, `Context`)
     and unsupported-profile placeholders whose symbol starts `ui::`;
     when the profile does not provide `ui` it emits `E0801` first and
     returns so no second, misleading diagnostic is produced. This covers
     direct `CodegenBackend` callers (no manifest → default `core`).
- **E0801 check location:**
  - HIR gate: `compiler/nexa-build/src/pipeline.rs`,
    `compile_target()` (after the `EmitRequest::Mir` early return,
    before codegen options are built)
  - MIR backstop: `compiler/nexa-codegen-c/src/emit.rs`,
    `CEmitter::check_supported()`
  - shared wording: `nexa_codegen::module_unavailable_message("ui",
    profile)` → `module \`ui\` is not available in profile \`core\`
    (allocator-capable profile required)` (X-27 text, §11.2)
- **X-27 test (core profile → E0801):** `cli_tests::
  x27_ui_component_in_core_profile_rejected_with_e0801` — package with
  `[runtime] profile = "core"` + `pub component Greet` + `main`:
  `nexa check` **passes** (2 functions analyzed), `nexa build --emit hir`
  **passes** (tooling view), `nexa build` **fails** with `E0801` and the
  module/profile message. **pass**
- **Positive test:** two parts, because a `server`-profile UI package
  cannot build until sub-task 3 replaces the unsupported-profile
  placeholders for UI builtins (verified: it currently fails with
  `E0801` on `Context::child` / `ui::Text`, i.e. no false *success*, but
  not yet a clean build):
  - committed here: non-UI `core` package builds cleanly (gate does not
    fire on non-UI references) — **pass** (step 4 of the CLI test)
  - `server` profile + UI component builds cleanly: **added with
    sub-task 3** (commit 3), where the UI runtime ops exist
- **Existing async E0801 regression:** `cli_json_diagnostics_on_error_
  and_e0801` **pass**, `async_example_rejected_with_e0801` **pass**
  (unchanged code paths; async checks were not touched — anti-shortcut
  rule 6).
- **Unit tests:** `nexa-build` `ui_gate::tests` (3): component detected;
  plain core program not detected; detected span lands at the component.
  `nexa-codegen-c` `ui_component_in_core_profile_rejected_with_e0801`:
  emission-level backstop returns `E0801` with the X-27 message and
  writes no object file. **All pass.**
- **MIR ICE fix (documented, minimal):** before this session, any `pub
  component` containing an element *panicked* (`no entry found for key`
  at `nexa-mir/src/lower.rs:565`) because element heads lower to
  `HirCallKind::Function` on a builtin symbol with no `hir.functions`
  entry. `lower_call` now routes such symbols through
  `hir.builtin_fns` (the canonical `ui::…` path published by HIR
  lowering) into `lower_builtin_fn`, which today produces the existing
  unsupported-profile placeholder. This is a **MIR lowering** change
  only (parser/sema/HIR lowering untouched — they are frozen); it is
  required for any codegen path to run at all and is the hook sub-task 3
  extends with real UI runtime ops. No HIR adjustment was needed.
- **Commit hash(es):** see §10 (`feat(codegen): profile-gate UI
  emission in core profile (X-27)`).

## 5. Sub-task 2 — UI Runtime Builtins

_Pending — appended by the sub-task 2 commit._

## 6. Sub-task 3 — UI Codegen

_Pending — appended by the sub-task 3 commit._

## 7. Sub-task 4 — End-to-End V-01

_Pending — appended by the sub-task 4 commit._

## 8. Tests

- New tests so far (sub-task 1): 5 — `ui_gate` unit ×3 (nexa-build),
  CLI X-27 ×1 (nexa), emission backstop ×1 (nexa-codegen-c).
- Regression: all 576 pre-existing tests still pass — **yes** (581/0
  across 55 binaries; the +5 are the new tests).
- Workspace test totals (before → after): 576/0 → 581/0.

## 9. Spec Corrections Made

_None so far._

## 10. Commits Created

1. `feat(codegen): profile-gate UI emission in core profile (X-27)` —
   sub-task 1 implementation, tests, and this report section.

## 11. What Was NOT Done

- The `server`-profile positive build test (needs sub-task 3's UI
  runtime ops); the gate itself is complete.
- `ui::run` (Provisional §9.3.9) and any host/preview integration —
  out of scope (9B/9G).

## 12. Remaining Open Questions

- Which profiles provide `ui` beyond the §1.5 floor (`core` cannot) is a
  `STANDARD_LIBRARY_SPEC` §2 matter owned by 9B/9G; this session
  provisionally treats every non-`core` profile as providing `ui` for the
  X-27 check. Not an OQ from UI_LANGUAGE §12 (none of the 13 open OQs is
  resolved here).
- OQ-UI-16 (erased escaping closure representation for `Handler<E>`)
  stays **open** — see sub-task 2/3 sections for how storage is handled
  without resolving it.

## 13. Next Session Handoff

_Pending — finalized at session end._

## 14. Final Honest Assessment

_Pending — finalized at session end._

