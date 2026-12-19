# Phase 09 9C-impl — Layout Engine Implementation Report

- **Date:** 2026-12-19
- **Branch:** `arena/feeffe73-nexa`
- **Base:** `9c0ea088e17ea23925ad093b44b7a2fc84342ae7`
- **Status:** **IMPLEMENTED AND VERIFIED FOR THE APPROVED 9C CONTRACT, WITH
  DEFERRED OPEN QUESTIONS.** The fixed-point/text-metrics foundation, pure
  measure/arrange engine, committed-tree adapter, and version-1 producer-owned
  Layout IR are present. V-LAY-C precedence is implemented as approved. No 9D
  implementation work was started.
- **Scope:** 9C only. No parser, sema, HIR, rendering, typography/HarfBuzz,
  navigation, animation, Android/iOS, 9B.1g, or Core-debt work was started.

## 1. Summary

The approved layout model is implemented in `runtime/nexa-ui/src/layout.rs`,
`runtime/nexa-ui/src/layout/ir.rs`, and
`runtime/nexa-ui/src/layout/engine.rs`:

- Signed 1/64-dp fixed-point `Lu`, checked conversion and arithmetic, and a
  deterministic `TextMetrics` interface with the explicitly Latin-only
  `nexa-latin-stub/v1` implementation.
- A versioned Layout IR schema (model version 1), stable path-based `NodeId`,
  committed `Node` adapter, explicit intrinsic/scroll measurement inputs,
  typed errors, and canonical JSON serialization using raw LU integers.
- A pure in-house measure/arrange engine for Column/Row flow, Stack overlay,
  clipping Scroll, constraints, gap/padding, alignment, RTL mirroring, leaves,
  Fragment flattening, and viewport-driven sizing.
- The approved V-LAY-C rule: fixed-size flow Spacers receive a tight main-axis
  constraint (`min = max = s`) and retain `s` even beyond a bounded parent
  maximum. The parent clamps its own frame and reports overflow. Ordinary flow
  children retain the parent's content maximum. The `overflow = false` case is
  tested: aggregate content and fixed child extents remain within the parent
  content bound.

The foundation and implementation are separate implementation steps. Each
step has a same-commit code/tests/report update. The initial foundation commit
is recorded below; Step 2 is the implementation commit containing this report
update. This report will be finalized with its exact Step 2 hash after that
commit is created.

`NFR-LAY-01` box-model parity applies unconditionally in 9C. The tests verify
bit-stable output on this host, including the canonical V-LAY-C JSON in both
debug and release builds; no Android/iOS runner was used, so cross-host parity
is **not claimed as empirically verified**. NFR-LAY-02 production text-geometry
parity remains **pending 9E** and the embedded HarfBuzz work; the 9C Latin stub
is not production typography.

## 2. Preconditions and verified baseline

### Toolchain

Rust 1.97.0 was provisioned from the documented PyPI wheels
`arena-rust-toolchain[all]==1.97.0`, extracted under `/tmp` (no rustup):

- `rustc 1.97.0 (2d8144b78 2026-07-07)`
- `cargo 1.97.0 (c980f4866 2026-06-30)`
- `rustfmt 1.9.0-stable`

### Untouched-tree baseline

Command: `cargo test --workspace --offline --no-fail-fast`

| Non-doc aggregate | Result |
|---|---:|
| Test binaries | 73 |
| Passed | **804** |
| Failed | **0** |
| Ignored | **0** |

This matches `reports/PHASE_09_9C_DESIGN_REPORT.md`. The overall command exits
101 only because the supplied toolchain has no `rustdoc`: 28 doctest targets
cannot launch it. The captured baseline is `/tmp/s/9c_impl_baseline.log`.

The post-foundation non-doc regression run was **810 passed / 0 failed / 0
ignored across 73 harnesses**, captured in
`/tmp/s/9c_impl_after_groundwork.log`.

## 3. Implementation steps and commits

### Step 1 — fixed-point and text-measure foundation

**Commit:** `6d8519d24e5e1bdc1d31c809191b0601808288ad`
(`feat(ui): add fixed-point and text metrics foundation`).

- Added `Lu` at 1/64 dp, checked finite/range conversion, and explicit
  round-half-to-even conversion; negative size values are rejected before
  quantization.
- Added `MetricsId`, `TextMetrics`, `TextRequest`, and `TextResult`; provided
  the deterministic ASCII-Latin stub `nexa-latin-stub/v1`. It is not a
  production font, shaper, complex-script implementation, or text-parity claim.
- Added the 9C module export and recorded approved ADR/NFR/ROADMAP/UI-language
  ownership decisions.
- Added six foundation tests. The post-step crate total was 59 tests.

### Step 2 — pure engine and producer-owned Layout IR

**Commit message:** `feat(ui): implement deterministic layout engine and producer-owned IR`
(the exact commit hash is recorded in the final report update after the commit).

- Added `LayoutNode`, `LayoutNodeKind`, `LayoutBox`, `LayoutIr`, `Viewport`,
  constraints, stable `NodeId` paths, and model version 1. `layout_committed`
  adapts the existing runtime node tree; `layout` accepts typed root lists;
  `layout_under_constraints` supports the unbounded hand-derived vector.
- Added deterministic canonical JSON with fixed field order, exact raw-LU
  coordinates, escaped strings, and committed child order.
- Added external `LayoutMeasurements` inputs for TextField/Image intrinsic
  sizes and Scroll offsets. The engine reads no runtime state or platform API.
- Implemented two-pass flow measurement and arrangement; logical RTL mirroring;
  Stack top-start overlay; Scroll clipping, unbounded scroll-axis child
  measurement and directional horizontal offsets; Text/Button measurement;
  explicit intrinsic leaf sizing; and transparent Fragment flattening.
- Kept the approved fixed-size overflow rule explicit in the implementation:
  only the Spacer's main-axis constraint is tightened to its requested size;
  ordinary children still receive the parent content maximum. The parent
  reports overflow when the aggregate exceeds its bounded maximum.
- Returns typed errors for malformed properties, duplicate/reserved identities,
  invalid constraints/dimensions, checked arithmetic overflow, unsupported
  text input, missing measurement inputs, and still-open sizing semantics.
- Updated the stale ADR/design status and crate documentation; corrected the
  prior report's obsolete conflict blocker and inaccurate claim that the Rust
  host had no reactive-update path.
- Step 2 code, tests, and this report update are in the same implementation
  commit.

## 4. Golden vectors, invariants, and edge coverage

All hand-derived vectors V-LAY-A through V-LAY-D pass in
`runtime/nexa-ui/src/layout/engine/tests.rs`:

| Vector | Verified result (raw LU, 1/64 dp) |
|---|---|
| **V-LAY-A** | Unbounded padded Column: root `1536 × 3712`; child frames `(768,768,0,640)` and `(768,1664,0,1280)`. |
| **V-LAY-B** | `38 × 20` Row: LTR children `x=0,w=640` and `x=1152,w=1280`; RTL `x=1792,w=640` and `x=0,w=1280`; source order is unchanged. |
| **V-LAY-C** | `30 × 20` Column clamps its root to `1920 × 1280`, sets `overflow=true`, and keeps the fixed Spacer at height `1600`. The canonical JSON bytes are asserted exactly. The non-overflow fixed-size case and ordinary-child maximum are tested separately. |
| **V-LAY-D** | `30 × 20` vertical Scroll emits a clip equal to its frame and keeps the `25 dp` child (`h=1600`) beyond the clip at zero offset. |

The engine tests also cover:

- Start/Center/End/Stretch alignment, including odd-LU center remainder and the
  approved unbounded Stretch default; gap, padding, empty containers, padding
  overflow, Stack overlay and logical start placement.
- Bounded generated Column/Row cases vary flow axis, direction, fixed extents,
  gap, padding and parent maximum, including padding overflow. Stack mirroring
  is checked when padding exceeds the frame; coverage also includes nested
  Row/Column/Row and horizontal Scroll RTL mirroring, nested Scroll clips,
  positive and invalid negative offsets, root/nested/empty Fragments,
  zero/multiple roots, and committed-node adaptation.
- Intrinsic TextField/Image sizes, Button/Text metrics, empty/ASCII/unsupported
  non-Latin text, table mismatch, Scroll input requirements, missing inputs,
  duplicate/reserved NodeIds, malformed properties, negative dimensions, and
  checked sum/coordinate/rectangle bounds.
- Repeatability of the layout value and canonical serialized bytes, input
  immutability, child ordering, non-negative output extents, and a representative
  containment-or-overflow invariant. The exact V-LAY-C serialized golden passes
  in both debug and release test builds.

`INV-1/12` are supported by the immutable function inputs and input-immutability
assertions; `INV-2/9` by repeated output/byte equality; `INV-3/4/5` by bounded,
overflow, containment and geometry tests; `INV-6/7/8` by Fragment, nested mirror and order tests. `INV-10` was checked by
code/dependency review; the engine uses no platform layout/text API or host-state
access. `INV-11` is not applicable yet:
there is no memoized or incremental layout path to compare.

## 5. Verification results

| Check | Result |
|---|---|
| Targeted `cargo test --offline -p nexa-ui --lib` | **89 passed / 0 failed / 0 ignored**. |
| Workspace `cargo test --workspace --offline --lib --tests` | **840 passed / 0 failed / 0 ignored across 73 harnesses**. Final log: `/tmp/s/9c_impl_final_workspace_complete.log`. |
| Release `cargo test --offline -p nexa-ui --release --lib` | **89 passed / 0 failed / 0 ignored**. Final log: `/tmp/s/9c_impl_final_release_complete.log`. |
| Targeted `rustfmt --edition 2024 --check` on `layout.rs` and the new `layout/{ir,engine}.rs` modules/tests | Passed. `lib.rs` has documentation-only changes; its unchanged code contains pre-existing workspace-format diffs. |
| `cargo fmt --all -- --check` | Fails on 91 pre-existing formatting diff headers across the workspace, including unchanged code sections in `lib.rs`; no unrelated files were globally reformatted. Log: `/tmp/s/9c_impl_final_fmt_workspace.log`. |
| `git diff --check` | Passed. |
| `cargo clippy --offline -p nexa-ui --all-targets` | Exit 0. Existing warnings remain in unchanged runtime FNV/key/sort code and ABI smoke-test `&PathBuf` helpers; no new layout/IR warnings. Log: `/tmp/s/9c_impl_final_clippy_final.log`. |
| Full workspace doctests | Not rerun: baseline already demonstrates the 28-target `rustdoc` launch limitation in this toolchain. No doctest success is claimed. |
| Android/iOS parity, benchmarks, device execution | Not run; no platform parity or performance measurement claim is made. |

The full non-documentation regression aggregate increased from 804 baseline
passes to 840, with **0 failures and 0 ignored**. The 36 added tests comprise
six foundation tests and 30 9C engine/IR tests.

## 6. Deferred questions and gaps

These remain open as directed; 9C does not silently decide them:

- **OQ-LAY-02:** host text drawing/line-break parity remains open and is
  explicitly listed as blocking full 9D rendering in `LAYOUT_ENGINE.md`.
- **OQ-LAY-03:** `Spacer(None)` has no selected sizing meaning; 9C returns an
  unresolved-question error. A nonzero Spacer without a flow main axis (Stack
  or single-node root) returns `SpacerRequiresFlowParent` rather than inventing
  an axis; `Some(0)` remains zero-size.
- **OQ-LAY-04:** no flex/grow/shrink/fill sizing vocabulary was added.
- **OQ-LAY-06:** a Scroll requires an explicit axis and offset input; default
  axis, owner/state integration and scroll-event behavior remain open.
- **OQ-LAY-07:** production font sizes, line-breaking, truncation and BiDi
  policies remain open. The deterministic stub is ASCII Latin only; embedded
  HarfBuzz and production text geometry remain 9E work.
- **OQ-LAY-08:** Button/TextField/Image intrinsic and minimum-size policy,
  touch-target enforcement and asset sizing remain open; this engine consumes
  explicit TextField/Image measurements and uses label metrics for Button.
- **OQ-LAY-10:** no source-level breakpoint/responsive vocabulary exists; only
  viewport-driven relayout is implemented.
- **OQ-LAY-11/12:** caller error policy, recursion limit, stable diagnostic codes
  and overflow/touch-target lint emitters remain open. This step returns typed
  `Result` errors and does not allocate diagnostic codes or emit lints.
- **OQ-LAY-13/14:** zero/multiple roots currently follow the document's proposed
  synthetic-Column behavior; the question remains open. Stable NodeId paths are
  produced, but downstream frame-diff requirements remain open.
- No layout performance benchmark or Android/iOS run was performed. The report
  makes no measured performance or cross-device parity claim.

OQ-LAY-01 is resolved to an embedded-HarfBuzz 9E production target with the 9C
Latin stub. OQ-LAY-05 defaults (absent alignment = Start; unbounded Stretch =
content cross), OQ-LAY-09 defaults (gap/padding = 0; Stack children top-start),
and OQ-LAY-15 (9C producer / 9D consumer) are resolved. OQ-UI-20/21, 9B.1g,
and Core debts were untouched. No parser, sema, HIR, or MIR changes were made.

## 7. Handoff — is 9D unblocked?

**The 9C producer/schema gate is complete, but full 9D rendering is not yet
unblocked.** 9D has a versioned IR and a deterministic producer to consume;
however, OQ-LAY-02 remains open and is explicitly marked as blocking 9D rendering
because the host's use of measured text/line breaks is not decided. Other open
Scroll/text policies also remain constraints. No 9D code or design work was
started in this task.
