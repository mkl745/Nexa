# Nexa Phase 09 Part 4 Report — 9A.1.3 UI Semantic Analysis

## 1. Executive Summary

9A.1.3 is implemented and green. Component declarations are collected into
`SemanticModel.components` with normalized `ComponentPropInfo` (step 1); element
heads, properties, children, embeds, keys, and view constructs are checked
against component signatures with the mandated §11 diagnostics (step 2); state
slots (owned-type rule), lifecycle hooks (uniqueness), and event handlers
(rule H: move closures, arity, return type, async per OQ-UI-7) are checked
(step 3). The new `tests/ui_semantic.rs` suite covers all 13 valid programs
V-01..V-13, the 22 required invalid cases X-01..X-05 / X-07..X-16 / X-18 /
X-22..X-24 / X-26..X-28 with their §11 expected codes, and 13 unit tests for
normalization, inference, hooks, handlers, and elements — **48/48 passing**.
Full regression: **567 passed / 0 failed** (519 baseline + 48 new, 54 suites).

No UI parsers were touched (9A.1.1/9A.1.2 remain as delivered). No OQ was
resolved; the 13 open questions stay open. Diagnostic codes were only added to
(E0602); existing codes were never renumbered or reworded.

## 2. Session Status

**Status: COMPLETE** — code, tests, and this report are committed (4 commits,
one per step). Toolchain re-provisioned in-session; `cargo test --workspace
--lib --tests` ends at 567/0.

## 3. Toolchain Provisioning

`/tmp` did not persist from the previous session, so Section 0 was re-run:

1. `pip download "arena-rust-toolchain[all]==1.97.0"` → 4 wheels (main +
   data1..data3).
2. Unzipped all four wheels; the package's built-in installer was **not** used
   (it fails with `Missing arena_rust_toolchain_data4` — known defect).
3. The three data parts form one concatenated zstd stream: `cat part_1 part_2
   part_3 > combined.tar.zst`, decompressed with the `zstandard` Python wheel
   (no `zstd` CLI on the host; `pip download zstandard --only-binary` + unzip,
   used via `PYTHONPATH`), then `tar -xf` → `/tmp/arena-rust-installed/prefix`.
4. `rustc 1.97.0` / `cargo 1.97.0` confirmed. All cargo commands use
   `PATH=/tmp/arena-rust-installed/prefix/bin:$PATH` and
   `CARGO_HOME=/tmp/cargo-home`.

Re-provision this way in any future session; `/tmp` is not persisted.

## 4. Step 1 — ComponentInfo registration and prop normalization

**Files:** `model.rs`, `builtins.rs`, `resolve.rs`, `lib.rs`, `diag_codes.rs`.

- `model.rs`: `ComponentPropInfo` (name, mode, display type, bounds) and
  `ComponentInfo` (decl, generics, properties, slots, builtin flag) plus
  `SemanticModel.components`.
- `builtins.rs`: builtin component definitions (10 builtin elements — Button,
  Text, TextField, Column, Row, Stack, Scroll, Fragment, Spacer, Image),
  `ui` module tree, `State`/`Handler`/`Vec` methods, opaque structs, `spawn`,
  prelude inserts; `derive_copy` for `DEF_UI_STATE`, `derive_clone` for
  `DEF_UI_STATE` + `DEF_UI_HANDLER` (V-13 `on_page.clone()`); callable
  properties typed `with_fn = Closure([borrow T], R)` /
  `update_fn = Closure([mut T], Unit)`; all State/Handler methods use
  `ParamMode::Borrow` receivers.
- `resolve.rs`: component collect arm, `resolve_component_signature` (property
  modes normalized via `apply_mode` + `normalize_ref`; malformed `children`
  declarations and `mut` properties → **E1013**), builtin-enum fallback in
  `resolve_assoc_path`, and a `module::Type::assoc` branch in
  `resolve_value_path` so `ui::TextRole::Heading` / `ui::Axis::Horizontal`
  resolve (fixes E0101 on three-segment enum paths).
- `lib.rs`: builtin component population + `check::ui::check_components` call
  after `check_bodies` (the call line lands with step 2's commit so each
  commit builds standalone).
- `diag_codes.rs`: **E0602** added (spawn outside a task scope) — the only new
  code; E1010–E1018 and W1001–W1002 already existed from 9A.1.1 and were not
  modified.

## 5. Step 2 — Element resolution and property checking

**Files:** `check/ui.rs` (new child module), `check.rs`.

- `check_element`: head resolved via `resolve_path_res` + recorded into
  `resolutions`; unresolved head → **E1014**; missing required property →
  **E1010**; unknown property (incl. children given to a component that
  declares none) → **E1011**; duplicate property → **E1012**.
- `check_prop_arg` ladder: peel the outer `Reference(Borrow, ·)` from the
  declared type; `Option<T>` → O2 `unify_quiet` (with deref-copy O2′) then O3
  against `T`, both guarded so float/int literals only unify with matching
  scalars (`role: 3.5` → **E0201**, `gap: 4.0` keeps `F32`); `Handler<E>` /
  `Option<Handler<E>>` closure args route to `check_handler_arg`; otherwise
  `check_expr` against the declared type (**E0201** on mismatch).
- Children: `Node` or `Vec<Node>` embeds only (**E0201**, X-14), leaf elements
  reject children (**E1011**, X-11), `{ children }` splices checked with
  reads-before-moves + manual dup-splice detection (**E0401**, X-13).
- Bounds: **E0210** for unmet element `where`-bounds, skipping inference
  subjects and `Ty::Param` subjects (V-04 `<T: Clone + Display>`).
- Keys: `key_conv_ok` requires `From<borrow K>` for `ui::Key` (**E0210**,
  X-24); unkeyed `for` over a stateful component → **W1001** (X-26; not
  emitted for builtin elements).
- View constructs: `if`/`else`, `for` (incl. `key`), `match` with
  element/block arms; element-site render-context rules.
- `check.rs` core (shared with step 3, committed here): closure
  `expected` borrow-peel before extracting param/return shapes (builtin
  callable params are `borrow closure(...)`), structural Closure–Closure
  `unify_inner` arm, `.iter()/.iter_mut()` yielding
  `Reference(Borrow|Mut, T)` in both `check_view_for` and core `check_for`,
  component-as-function **E1015** guard, `ui::spawn` guards (**E0602** outside
  task scope, **E1016** in render context), clone availability special-case,
  and `check_exhaustiveness_pats` extraction.

## 6. Step 3 — State, hooks, and handler shape rule H

**Files:** `check/ui.rs`, `check.rs`.

- **State** (`check_state_decl`): annotated init unified against the
  annotation; unannotated init defaults via `default_ty`, with a deref-copy
  step so `state count = start` (`start: borrow I32`) stores `I32`;
  owned-type rule — view/reference slot types → **E1018** (X-22 keeps
  `borrow str` an error); slot bound as an immutable `ui::State<T>` local and
  pushed to `ComponentInfo.slots`.
- **Hooks**: duplicate lifecycle hook kind → **E1016**; hook bodies are
  ordinary Core blocks checked inside a `move` closure frame but exempt from
  the rule-H handler capture checks, so V-13's `on update` may read borrow
  properties; `ui::spawn` is allowed in hooks (render context off).
- **Rule H** (`check_handler_arg` → `pending_handler_check` → `check_closure`
  → `check_handler_captures`): closure typed against `|E| -> _` so omitted
  Compact parameter types infer from the event; body must return `()` or
  `Future<()>` (**E0201**, X-03); async handler bodies accepted (OQ-UI-7);
  captures checked as — State handles exempt (Copy/escapable);
  `move` capture of a `borrow`-mode property → **E0410** (X-08);
  non-move capture of a view → **E0412** (X-07); non-`Copy` non-move capture →
  **E0412**; `move` + non-`Copy` + take-self blocker → **E1017** (X-09,
  modelled with a user `take self` method per the spec's "assume").
- **Capture-set correctness** (two bugs found by the suite):
  1. `closure_frames` mixes symbols declared inside a closure with captured
     outer symbols, so `apply_captures` recorded borrows/moves of a closure's
     own parameters (v02 E0402). Fix: a parallel `capture_frames` stack —
     `note_capture` inserts into both, and handler checks + `apply_captures`
     consume only the captured-outer set.
  2. Plain reads through borrow-mode call arguments never reached
     `expr_place`, so `label` in X-07's `write(label)` was never noted as a
     capture (x07 lost its E0412). Fix: `use_place` now calls `note_capture`
     for any local read inside a closure frame. Verified against the full
     suite — no borrow/move regressions.

## 7. Step 4 — Tests

**File:** `compiler/nexa-sema/tests/ui_semantic.rs` (self-contained
`analyze`/`assert_codes`/`assert_clean` harness on `Surface::Mixed`).

### A. Valid §10 programs — 13/13 clean

V-01 toggle (compact), V-02 notes keyed list, V-03 todo `iter_mut`, V-04
generic bounds, V-05 accordion string keys, V-06 modal handler children,
V-07 toggle (Pro spelling), V-08 status enum state + hooks, V-09 login
two-way bindings, V-10 gallery keyed strings + match element, V-11 counter,
V-12 card compact/Pro, V-13 pager conditional root + cloned handler — all
`assert_clean`.

### B. Invalid §11 cases — 22/22 with expected codes

| ID | Expected | ID | Expected |
|---|---|---|---|
| X-01 | E1010 | X-13 | E0401 |
| X-02 | E0201 | X-14 | E0201 |
| X-03 | E0201 | X-15 | E1011 |
| X-04 | E0403 | X-16 | E1012 |
| X-05 | E0201 | X-18 | E1014 |
| X-07 | E0412 | X-22 | E1018 |
| X-08 | E0410 | X-23 | E0201 |
| X-09 | E1017 | X-24 | E0210 |
| X-10 | E0601 | X-26 | W1001 |
| X-11 | E1011 | X-27 | sema-clean (E0801 at emission = 9A.1.4) |
| X-12 | E1013 | X-28 | E1016 |

Codes were taken from UI_LANGUAGE.md §11 and verified against
`diag_codes.rs` meanings before use. X-06/X-17/X-19/X-20/X-21/X-25/X-29 are
outside the required set (parser-side or later sub-phases).

### C. Unit tests — 13

- Normalization: Compact vs Pro prop (name, mode, display type) equality;
  `children` without `take` → E1013.
- State: default inference + owned rule (E1018 on `borrow str`).
- Hooks: duplicate `on mount` → E1016; `ui::spawn` in hook body clean.
- Handlers: async body accepted; non-`()`
  return → E0201.
- Elements: duplicate + unknown props (E1012/E1011); component instantiated
  as a function → E1015.
- Spawn: core-profile `ui::spawn` → E0602.
- Keys: string keys clean, struct keys → E0210 unless a user
  `impl From<borrow Id> for ui::Key` exists (impl body must diverge —
  `std::panic("key")`); unkeyed loop over builtin elements does not warn
  (W1001 is for stateful components only).

### D. Regression

`cargo test --workspace --lib --tests`: **567 passed / 0 failed** (54
suites). Baseline before this part: 519/0 (53 suites). No existing test or
diagnostic was modified.

### E. Development history (test runs)

Run 1: 35/48 (fixture parse defects). Run 2: 43/48 — fixes: assoc-path
resolution, closure expected-form borrow-peel, state deref-copy, `pub` user
types in `pub` signatures. Run 3: 47/48 — fixes: `derive_clone` for
Handler, `iter()` reference yields in core `check_for`, scope reuse for
component params (E0410/X-08), `pub enum Load`. Run 4: 47/48 with the
capture-frames split (v02 fixed, x07 regressed) → `use_place` capture
noting → **48/48**, then full suite 567/0.

## 8. Spec Corrections and Fixture Adaptations

Documented, not silently patched (no parser was modified):

1. **`log()` is not a registered builtin** (used in §10 V-08/X-07 prose).
   Fixtures call `std::console::write` bound via `let ignored = ...`
   (which also surfaces W0201 for the unused `Result`, intentionally).
2. **Bare `Vec<I32>` resolves to E0101** without an import; fixtures add
   `use std::collections::Vec;` (verified working).
3. **§234 vs V-13**: §234's rule-H capture wording would reject V-13's
   `on update` reading the borrow property `page_count`. Adopted
   interpretation (required by V-13 being valid): hooks are `move` frames
   but are **not** subject to the handler view-capture checks; only element
   `on_*` handlers are. Needs spec confirmation (see §11).
4. **Option-prop forwarding (O2/O3)** is an implementation ladder, not spec
   text; forwarding a coerced Option value through nested Options remains a
   known gap (no §11 case mandates it).
5. **Parser constraints hit by fixtures**: identifiers may not start with
   `_` (E0001) — use `let ignored = ...`; Core/Pro function-body `let`
   statements require a trailing `;` (E0002) while component-member lets and
   `state` decls must not have one.
6. **X-09** models the spec's assumed `Sender::send_sync(take self, take
   msg)` with an equivalent user `take self` method (no builtin Sender).
7. **X-27** asserts sema-clean only; the mandated **E0801** (module `ui`
   unavailable in profile `core`) is an emission-phase diagnostic owned by
   9A.1.4.

## 9. Commits Created

| # | Hash | Subject |
|---|---|---|
| 1 | `e122564` | Phase 09 Part 4 step 1 — ComponentInfo registration and prop normalization |
| 2 | `39c7deb` | Phase 09 Part 4 step 2 — element resolution and property checking |
| 3 | `1acf6d7` | Phase 09 Part 4 step 3 — state, hooks, and handler shape rule H |
| 4 | (this commit) | Phase 09 Part 4 step 4 — UI semantic tests and report |

Each commit was tested in isolation (stashed remainder, full workspace run)
before landing: steps 1–3 keep the 519-test baseline green; step 4 adds the
48-test suite → 567/0.

## 10. What Was NOT Done

- **Optional Step 0** (view_entry EBNF hygiene): not done — non-blocking by
  design; grammar files untouched.
- **Parsers untouched** (9A.1.1/9A.1.2 as delivered); no silent parser
  patches.
- **No OQ resolved** — all 13 open questions remain open.
- **No HIR lowering, codegen, or 9A.1.4 work.**
- X-06/X-17/X-19/X-20/X-21/X-25/X-29 checks/tests not required by the task
  list: in particular **X-20** (`break`/`continue` inside a view `for`) and
  **X-29** (`!Send` capture → E0603) are not implemented, and **W1002**
  (direct state write in a render expression) has no mandated §11 case and
  is not emitted. E1019+, E1020–E1099, W1003–W1099 remain reserved.
- Known gap: Option-prop forwarding (see §8.4) and emission-phase E0801 for
  X-27 (9A.1.4).

## 11. Remaining OPEN Questions

1. **Hook capture rule tension (§234 vs V-13)** — implementation follows
   V-13 (hooks exempt from handler view-capture checks). Needs a spec
   decision; no OQ number was opened or resolved here.
2. **Option-prop forwarding** through nested `Option` after O2/O3 coercion —
   no mandated case; may surface when user components forward optional props.
3. **X-27 / E0801** — deferred to 9A.1.4 emission; sema must stay clean for
   components in profile `core`.
4. **W1002** — code reserved (pre-existing), no emission site; clarify its
   mandated trigger in a future spec pass.

## 12. Next Session Handoff

- **Next task:** 9A.1.4 (UI lowering/emission). Inputs from this session:
  `SemanticModel.components` (normalized props, slots), resolutions recorded
  for every element head, `functions` analyses for components, and the
  diagnostic families E1010–E1018 / W1001–W1002 (E0602 added).
- **Environment:** re-provision Rust per §3 (`/tmp` is wiped between
  sessions); verify repo state by file content, not commit hashes (shallow
  clone); branch `arena/d7236542-nexa`.
- **Test commands:**
  `cargo test -p nexa-sema --test ui_semantic` (48) and
  `cargo test --workspace --lib --tests` (567).
- **Reminders:** additive-only diagnostics; never touch the UI parsers; do
  not resolve OQs; one commit per step; parser bugs → document, don't patch.

## 13. Final Honest Assessment

The required scope is met: all 13 valid programs are clean, all 22 required
invalid programs emit exactly their §11 codes, the 13 unit tests pass, and the
519-test baseline is intact (567/0 total). The implementation follows the
spec where it is unambiguous and documents every divergence (§8). The two
subtle capture-tracking bugs (v02/x07) were fixed at their root rather than
worked around in fixtures. Confidence is high for the covered surface;
Option-prop forwarding, X-20/X-29, W1002, and emission-phase E0801 remain
open by scope, not by oversight.
