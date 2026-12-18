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

All four sub-tasks are complete and committed (§10): the UI runtime
builtins (`runtime/nexa-ui`), HIR→C emission for the `ui::*` surface, and
the V-01 end-to-end compile-and-run test. Final regression: **595 passed /
0 failed** across 57 test binaries (576 pre-existing + 19 new).

## 2. Session Status

PASSED — all four sub-tasks implemented, tested, and committed (§10);
full regression 595/0.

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
  - after sub-task 2: **591 / 0** (57 binaries, +10)
  - after sub-task 3: **593 / 0** (+2)
  - after sub-task 4 (final): **595 passed / 0 failed** across 57 test
    binaries (+19 new tests total; every pre-existing test still passes)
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
    sub-task 3** (commit 3), where the UI runtime ops exist — now landed:
    `native_tests::ui_component_in_server_profile_builds_object` and
    `cli_tests::ui_component_in_server_profile_builds_and_runs` both
    **pass**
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

- **Runtime crate created or extended:** created `runtime/nexa-ui`
  (crate `nexa-ui`), registered in the workspace `Cargo.toml` members
  and `workspace.dependencies`. Following the repo's established
  two-layer split (`runtime/nxr-core` C ABI vs `runtime/nexa-runtime-core`
  Rust surface, `docs/runtime/RUNTIME_API.md`), the builtins exist in
  both surfaces:
  - **C ABI (normative for generated artifacts):**
    `runtime/nexa-ui/nxr_ui.h` + `nxr_ui.c` — the surface
    `nexa-codegen-c` embeds into generated translation units exactly like
    `nxr-core` (single-TU, `NXR_API = static`).
  - **Rust surface:** `runtime/nexa-ui/src/lib.rs` — safe-Rust mirror of
    the same semantics for host tooling and unit testing. (The brief's
    "follow how nexa-async exposes its functions" does not apply:
    `nexa-async` exposes no C ABI at all; the C-ABI precedent in this
    tree is `nxr-core`, which is what this session follows.)
- **Builtins implemented** (exactly the set §9.3 + `lower.rs` emit — no
  invented §9.3 entries; `ui::if_else`/`ui::for_each`/`ui::match_arms`
  from the brief's illustrative list do **not** exist in §9.3 and were
  not added):

  | §9.3 form | C ABI (`nxr_ui.h`) | Rust surface | Semantics (minimal this session) |
  |---|---|---|---|
  | element call head (`ui::Text`, `ui::Column`, `ui::Fragment`, …) | `uint64_t nx_ui_element(uint64_t ctx, const char *kind, size_t nprops, const nx_ui_prop *props)` | `UiRuntime::element(&ctx, kind, props) -> Node` | Builds one node record: kind (borrowed static string), context, copied prop array; a prop named `children` with kind `NX_UIV_NODES` becomes the node's children (handles copied into an owned array). No layout/render. |
  | `ui::Fragment(__ctx, kids)` | same `nx_ui_element` with kind `"Fragment"` | `UiRuntime::fragment(&ctx, children)` | Wrapper over element. |
  | `__ctx.child(σ, key)` | `uint64_t nx_ui_context_child(uint64_t ctx, uint64_t slot, uint64_t key)` | `Context::child(slot, key)` | New frame record (parent, slot, key); Rust `Context` carries the full `(slot, key)` path — the §4.6 instance identity. |
  | `__ctx.keyed(k)` | `uint64_t nx_ui_context_keyed(uint64_t ctx, uint64_t key)` | `Context::keyed(key)` | Frame with the loop key, slot 0. |
  | root context (host side, stands in for Provisional `ui::run`) | `uint64_t nx_ui_context_root(void)` | `Context::root()` | Creates the root frame. |
  | `ui::Key::none/index/from` | `nx_ui_key_none / nx_ui_key_index / nx_ui_key_from_i64 / nx_ui_key_from_str` → `uint64_t` | `Key::none/index/from_i64/from_str`, `.raw()` | `none = 0`; `index(i) = (i+1)*2654435761` (nonzero); `from_*` = FNV-1a (nonzero-fixed). Same constants on both surfaces (cross-checked by test). |
  | `ui::__state_slot::<T>(__ctx, ord, || init)` | `nx_ui_state_slot(ctx, ordinal, size)` + `nx_ui_state_is_fresh` + `nx_ui_state_read/write` | `UiRuntime::state_slot(ctx, ord, init) -> State<T>` | Slot keyed by (ctx path, ordinal) with `size`-byte storage. Freshness is consumed once, so generated code evaluates the initializer thunk exactly once on creation and drops it unevaluated afterwards (§9.3.1). Typed read/write are `memcpy`-based; non-`Copy` `T` is out of scope (9B). |
  | `state.get()/set(v)` | via `nx_ui_state_read/write` | `State::get/set` (+ `take_fresh`) | Copy-through storage. |
  | `ui::Handler::new(closure)` (rule H) | `uint64_t nx_ui_handler_new(nx_ui_thunk thunk)` | `UiRuntime::handler_new(f) -> Handler<E>` (+ `Handler::call`) | Stores `{fn, env, env_size}` (Rust: `Rc<dyn Fn(E)>` with a 1-based handle id). **Stored, never invoked by the C surface** — invocation would pick a representation for erased escaping closures, which is exactly OQ-UI-16; the OQ stays open. The Rust `Handler::call` exists only for host-side tests. |
  | `ui::__hook_mount/update/unmount(__ctx, closure)` | `void nx_ui_hook(uint64_t ctx, int kind, nx_ui_thunk thunk)` | `UiRuntime::hook/hook_mount/hook_update/hook_unmount` (+ `hook_registered`) | One stored hook per (instance, kind); a re-render's closure replaces it (§9.3.1). Never invoked (9B). |
  | inspection (this session's observable output) | `nx_ui_node_count / nx_ui_node_kind / nx_ui_dump` | `Node::count / find / render` | Recursive indented dump, e.g. `Column(gap: 4)` + nested children; prop values render as `"str"`, numbers, `true/false`, `<none>`, `<handler#N>`, `<state#N>`. |
  | `ui::spawn`, `State::with/update/get_clone/replace`, `Handler::call/new_async` in **generated code**, `Key::from` exotic key types | **not implemented** — they keep the existing unsupported-profile `E0801` path | n/a | Not needed by V-01; listed in §11/§12. |

- **Full vs minimal behavior:** minimal — construction + inspection
  only. Nodes/contexts/state/handlers live in process-lifetime arenas
  (no reclamation, no reactive re-render, no layout, no drawing). The
  tree (or its dump) is the observable output, per the brief.
- **C ABI smoke test:** `runtime/nexa-ui/tests/test_nxr_ui.c` (driver)
  + `tests/smoke_embedded.c` (single-TU wrapper reproducing the
  generated-code shape) compiled by `tests/c_abi_smoke.rs` with
  `-std=c11 -Wall -Wextra -Werror` — **compiles clean, runs, exit 0**,
  stdout:
  ```
  Column(gap: 4)
    Text(text: "hi")
    Button(label: "go", on_click: <handler#1>)
  C_ABI_OK
  ```
  and the Rust harness asserts each line plus `C_ABI_OK`. **pass**
- **Unit tests:** 10 total for the crate, all pass —
  - Rust mirror (`src/lib.rs`): **8** — element props+children
    extraction and render; fragment; context path accumulation and
    distinct identity; key distinctness/determinism; state slot
    init-once + freshness + per-(ctx,ordinal) separation; handler store
    and invoke; hook register/replace per instance; a V-01-like
    end-to-end sequence building and inspecting the tree (Column +
    conditional Button + handler, `count == 2`, render assertions,
    closure still callable after tree build).
  - Integration (`tests/c_abi_smoke.rs`): **2** — the C ABI smoke test
    above; Rust/C key-value parity probe (`Key::index(0) == 2654435761`,
    `Key::none() == 0`, FNV distinctness).
- **Commit hash:** see §10 (`feat(runtime): implement UI runtime
  builtins per §9.3`).

## 6. Sub-task 3 — UI Codegen

- **HIR→C codegen for `ui::*` calls (non-UI path untouched):** implemented
  as MIR runtime ops plus `nexa-codegen-c` emission — HIR lowering is
  frozen (9A.1.4) and was **not** touched.
  - **`nexa-mir` `RuntimeOp` variants** (ir.rs): `UiElement { name }`,
    `UiContextChild`, `UiContextKeyed`, `UiKeyNone`, `UiKeyIndex`,
    `UiKeyFromI64`, `UiKeyFromStr`, `UiStateSlot`, `UiStateGet`,
    `UiStateSet`, `UiHandlerNew`, `UiHook { kind }`.
  - **Lowering hooks** (lower.rs) on the existing builtin dispatch, so the
    non-UI arms are byte-identical:
    - `lower_builtin_fn`: `ui::__state_slot` → `UiStateSlot`;
      `ui::__hook_{mount,update,unmount}` → `UiHook {0|1|2}`; `ui::*`
      names in the §4.7 element list → `UiElement` (the element call heads
      arrive here via the commit-1 `HirCallKind::Function` dispatch);
      everything else keeps the existing `UnsupportedProfile` fallback
      (`nxr-async`/`nxr-sys` feature split unchanged).
    - `lower_builtin_assoc`: `Handler::new` → `UiHandlerNew`;
      `Key::none/index` → `UiKeyNone/Index`; `Key::from` → `UiKeyFromI64`
      for integer key types, `UiKeyFromStr` for `str`/`String`, otherwise
      the existing unsupported-profile fallback.
    - `lower_builtin_method`: `Context::child/keyed` → `UiContextChild/
      Keyed` (receiver + args), `State::get/set` → `UiStateGet/Set`.
    - All UI op arguments are bound through fresh temporaries
      (`lower_ui_operand`) so codegen always sees addressable places
      (`&value` for state writes, closure binding for thunks) — matching
      §9.3.2's "evaluate into temporaries before the call".
  - **`nexa-codegen-c` emission** (emit.rs):
    - Embeds `nxr_ui.h`/`nxr_ui.c` after `nxr-core` with
      `#define NXR_UI_EMBEDDED 1` — the same single-TU shape as nxr-core
      (unused builtins are already covered by `-Wno-unused-function` in the
      link flags).
    - **UI handle adts (`Node`/`State`/`Handler`/`Key`/`Context`, any
      generic instantiation) lower to plain `uint64_t`** in generated C
      (`c_ty`), and their struct definitions are skipped — handles cross
      the `nxr_ui` boundary without conversion.
    - Element calls emit an `nx_ui_prop[]` array in §4.7 declaration order
      with a per-type packer: `str`/`String`→`NX_UIV_STR`, floats, ints,
      `Bool`, fieldless enums (`Align`/`Axis`/`TextRole` tags)→`U64`,
      `Option<T>` props → a **runtime tag test** (`Some` packs the payload,
      `None` packs `NX_UIV_NONE`), `Vec<Node>`→`NX_UIV_NODES`,
      `State<E>`→`NX_UIV_STATE`, `Handler<E>`→`NX_UIV_HANDLER`. Unknown
      prop types fail with `E0920` (never silent).
    - `nx_ui_state_slot` emission runs the fresh-guard exactly as §9.3.1
      requires: allocate, `if (fresh) { T v = thunk(); write; }` — the
      initializer thunk is invoked at most once per (instance, ordinal).
      `State::get/set` emit `nx_ui_state_read/write` with `sizeof(T)`.
    - `Handler::new`/hooks emit an `nx_ui_thunk` literal
      `{ .fn = mangled closure, .env = &closure or NULL, .env_size }` —
      stored, never invoked (OQ-UI-16 stays open, §11/§12).
  - **Two correctness fixes found while bringing up emission** (both
    required, neither touches frozen stages):
    1. `nexa-mir` `mono_adt`: the five opaque UI handles are now `Copy`
       (`!info.opaque || is_ui_handle`) — §9.3.6/§9.3.7 require
       `Context`/`State` to be `Copy`, and without it every read (context
       receiver, state in `if open.get()`, closure captures) became a move
       and failed MIR verification with `E0913`. Other opaque adts
       (Path/File/…) keep their move semantics.
    2. `nexa-ui/nxr_ui.h`: `#include "nxr_core.h"` is now guarded by
       `#ifndef NXR_CORE_H` — generated translation units inline nxr-core
       as text and pass no `-I`, so an unguarded include was a link-time
       `fatal error`. Also fixed `display_name` matching for generic
       instantiations (`Handler<ClickEvent>`): `is_ui_handle_adt` strips
       the `<…>` suffix, and the X-27 backstop (`ty_references_ui`) now
       routes through the same helper — closing a gap where a
       `core`-profile component taking `Handler<T>` would have slipped
       past the E0801 gate (regression test added below).
- **Observability:** the embedded runtime's `nx_ui_dump`/`nx_ui_node_count`
  are the inspectable in-memory tree (§1 scope); exercised end-to-end in
  sub-task 4 (§7).
- **Tests added:**
  - `ui_component_in_server_profile_builds_object` — the X-27 **positive
    server-profile case deferred from sub-task 1** (report §4/§11): V-01
    source, `RuntimeProfile::Server`, `ArtifactKind::Object` builds clean
    (compiled with `-Wall -Wextra -Werror`), emitted C contains the
    embedded runtime and generated calls for element/state/handler/context.
  - `handler_typed_component_in_core_profile_rejected_with_e0801` —
    guards the generics gap in the backstop: `Handler<()>` in a `core`
    component fails with E0801 + the §11.2 message.
  - Harness refactor: `build_file` now delegates to `build_file_with(…
    Option<RuntimeProfile>)` with a `build_file_profiled` wrapper — no
    existing call sites changed.
- **Regression:** all pre-existing tests pass — **yes**; workspace
  591/0 → **593/0** (57 binaries; +2 new tests). Non-UI emission is
  byte-for-byte on the old paths (the only shared-code change is the
  additive `is_ui_handle_adt` branch in `c_ty`/`define_ty`).

## 7. Sub-task 4 — End-to-End V-01

- **V-01 (`Toggle`) compiles and runs end-to-end:** parse → sema → HIR →
  MIR → C → object → harness main → `cc -Werror` → run, with the
  inspectable in-memory tree as the observable output. The harness is
  appended to the emitted C (single TU, same shape as generated code) and
  declares:
  - `native_tests::v01_toggle_end_to_end_dumps_tree` — builds V-01
    (`RuntimeProfile::Server`, `ArtifactKind::Object`), extracts the
    `Vec<ui::Node>` parameter type from Toggle's forward declaration,
    appends a harness `main` that creates a root context, builds one `Text`
    child, passes it as `children`, calls `nx_u_Toggle`, prints
    `nx_ui_node_count` + `nx_ui_dump`, compiles with the linker's exact
    flag set (`-std=c11 -Wall -Wextra -Werror … -lm`) and asserts the
    exact stdout:
    ```
    count=2
    Column(gap: 4, padding: <none>, align: <none>)
      Button(label: "toggle", on_click: <handler#1>, enabled: <none>, a11y_label: <none>)
    ```
    `count=2` (not 3) while a child was passed proves the §9.3.1
    conditional embed is observable: the child is only embedded when the
    state is open, and the toggle starts closed. **pass**
  - `cli_tests::ui_component_in_server_profile_builds_and_runs` — full
    project (`[runtime] profile = "server"`, component + `main`):
    `nexa check` **passes**, `nexa build` **passes**, `nexa run`
    **passes** and prints `uisrv ok`. **pass**
- **Build/link/run verification:** the harness binary exits 0; every C
  translation unit (generated + embedded `nxr-core` + embedded `nxr-ui`)
  compiles clean under the production warning set (`-Werror`, including
  `-Wmissing-braces`, which shaped the `NX_UIV_NONE` union initialiser).
- **Regression:** all pre-existing tests pass — **yes**; workspace
  593/0 → **595/0** (57 binaries; +2 new tests).

## 8. Tests

- New tests: 19 — sub-task 1: `ui_gate` unit ×3 (nexa-build), CLI X-27
  ×1 (nexa), emission backstop ×1 (nexa-codegen-c);
  sub-task 2: `nexa-ui` Rust unit ×8, C ABI integration ×2;
  sub-task 3: server-profile object build ×1, `Handler<T>` core backstop
  ×1 (nexa-codegen-c);
  sub-task 4: V-01 end-to-end dump ×1 (nexa-codegen-c), server-profile
  CLI build+run ×1 (nexa).
- Regression: all 576 pre-existing tests still pass — **yes** (final
  595/0 across 57 binaries; the +19 are the new tests).
- Workspace test totals (before → after): 576/0 → 595/0.
- Targeted re-checks: existing async E0801 tests
  (`cli_json_diagnostics_on_error_and_e0801`,
  `async_example_rejected_with_e0801`) pass; X-27 core rejection passes;
  `nexa-ui` 10/10; `nexa-sema` 49/49 and `nexa-parser` 30/30 (frozen
  stages byte-identical to HEAD).

## 9. Spec Corrections Made

_None._ UI_LANGUAGE.md was followed as written; the one place where
reality disagreed with the spec (MIR treated the opaque UI handles as
move-only while §9.3.6/§9.3.7 require `Context`/`State` to be `Copy`)
was fixed on the implementation side, not the spec side (§6).

## 10. Commits Created

1. `feat(codegen): profile-gate UI emission in core profile (X-27)` —
   sub-task 1 implementation, tests, and this report section.
2. `feat(runtime): implement UI runtime builtins per §9.3` — sub-task 2
   (`runtime/nexa-ui`), tests, and §5.
3. `feat(codegen): emit C calls for UI runtime builtins` — sub-task 3
   implementation, tests, and §6.
4. `test(codegen): end-to-end UI compile and run (V-01)` — sub-task 4
   tests, this report's final sections (§7/§8/§13/§14), and §1–§3
   session status.

## 11. What Was NOT Done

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

- **Done this session (4 commits):** X-27 profile gating (`f558357`),
  `runtime/nexa-ui` builtins (`13b5d15`), UI codegen (`571c735`), V-01
  end-to-end (this commit). Workspace: **595 passed / 0 failed**, no new
  warnings (the one `nexa-sema` dead-const warning is pre-existing and
  untouched).
- **Frozen stages honored:** parser, sema, and HIR lowering are
  byte-identical to HEAD (`git diff HEAD -- compiler/nexa-parser
  compiler/nexa-sema compiler/nexa-hir` is empty). Do NOT run
  workspace-wide `cargo fmt` — it reformats the frozen crates (they are
  not rustfmt-clean at baseline); use `cargo fmt -p <crate>` for crates
  this line of work touches.
- **If continuing UI work (9B+):** the next levers are `ui::run`
  (Provisional §9.3.9), handler invocation (OQ-UI-16), reactive state
  (`State::with/update/get_clone/replace` — `get_clone` needs deep-copy
  semantics not provided by the handle read), `ui::spawn`, and
  layout/rendering (9C/9D). All of those currently fail with E0801-style
  unsupported-profile paths or E0920 — never silently.
- **Manual verification recipes:**
  - X-27 core rejection: `nexa build` on a `[runtime] profile = "core"`
    package with a component → `error[E0801] … module \`ui\` is not
    available in profile \`core\``; `check`/`--emit hir`/`--emit mir`
    pass.
  - End-to-end tree: `cargo test -p nexa-codegen-c --test native_tests
    v01_toggle_end_to_end_dumps_tree -- --exact`.
  - C ABI smoke: `cargo test -p nexa-ui --lib --tests` (compiles
    `runtime/nexa-ui` single-TU with `-Werror` and asserts the dump).

## 14. Final Honest Assessment

- **Deliverables vs brief:** all five brief items are done — (1) X-27
  profile gating with the positive server case; (2) `runtime/nexa-ui`
  with unit + C ABI smoke tests; (3) HIR→C codegen for the `ui::*` calls
  the frozen HIR emits (non-UI path untouched); (4) V-01 end-to-end with
  observable output; (5) full regression 576 → 595/0, no new warnings.
  Report complete in all 14 sections; four commits, one per sub-task.
- **Scope discipline:** no invented §9.3 builtins (the brief's
  `ui::if_else`/`ui::for_each`/`ui::match_arms` examples do not exist in
  §9.3 and were not added); no parser/sema/HIR changes; no OQ resolved
  (all 13 stay open, OQ-UI-16 explicitly still open); async E0801
  behavior untouched; no reactive/layout/rendering — an inspectable
  in-memory tree only.
- **Honest limits of the result:**
  - The runtime is construction + inspection only: no re-render loop, no
    reclamation, thunks stored but never invoked (9B).
  - `State<String>`-style non-`Copy` payloads would alias through the
    handle `memcpy` read — only `Copy` payloads (V-01 uses `Bool`) are
    sound today; `get_clone`/`with`/`update` remain unsupported (E0920/
    E0801 paths).
  - Node `kind`/string props are borrowed (static or caller-owned) —
    fine for generated code (string literals), a footgun for manual FFI
    callers who free early.
  - Profile → `ui` availability beyond the §1.5 floor is provisionally
    "every non-core profile" (§12).
  - The X-27 gate keys on HIR references; a hypothetical UI use visible
    only after MIR construction would be caught by the codegen backstop,
    not the package gate.
