# Phase 09 9C-impl — Layout Engine Implementation Report

- **Date:** 2026-12-19
- **Branch:** `arena/feeffe73-nexa`
- **Base:** `9c0ea088e17ea23925ad093b44b7a2fc84342ae7`
- **Status:** **BLOCKED — fixed-point/text-measure foundation is committed; the
  measure/arrange engine and Layout IR producer are stopped at the exact
  normative contradiction in §4.** No precedence was chosen.
- **Scope:** 9C only. No 9D rendering work was started.

## 1. Summary

The approved decisions were recorded: ADR-0023 is accepted as-is; OQ-LAY-01
selects embedded HarfBuzz as the 9E production target with a deterministic
ASCII-Latin `TextMetrics` stub in 9C; the recommended OQ-LAY-05 and OQ-LAY-09
defaults are accepted; and 9C owns the Layout IR schema as producer for 9D and
Phase 10. NFR-LAY-01 box-model parity applies unconditionally in 9C. The
production text-geometry portion is marked pending 9E, not blocked forever.

The baseline gate passed: **804 passed / 0 failed / 0 ignored across 73
non-documentation test binaries**, matching the 9C design report. The 28
doctest targets remain rustdoc-limited in this environment.

A first implementation step adds the checked 1/64-dp conversion and the pure
text-measure interface with a deterministic Latin-only stub, with six new tests.
Before implementing measure/arrange, inspection exposed an unresolved conflict:
flow-child main-axis constraints and invariant INV-3 require a child to fit the
parent's maximum, while golden vector V-LAY-C requires an explicitly sized
Spacer to exceed that maximum and remain 25 dp high. The brief says to stop on
normative ambiguity, so no layout semantics were selected for that case. The
exact user question is in §4.

## 2. Preconditions and baseline

### Toolchain

Rust 1.97.0 was provisioned from the documented PyPI wheels
`arena-rust-toolchain[all]==1.97.0`, extracted under `/tmp` (no rustup):

- `rustc 1.97.0 (2d8144b78 2026-07-07)`
- `cargo 1.97.0 (c980f4866 2026-06-30)`
- `rustfmt 1.9.0-stable`

### Untouched-tree regression baseline

Command: `cargo test --workspace --offline --no-fail-fast`

| Non-doc aggregate | Result |
|---|---:|
| Test binaries | 73 |
| Passed | **804** |
| Failed | **0** |
| Ignored | **0** |

This matches `reports/PHASE_09_9C_DESIGN_REPORT.md`'s required 804/0/0
aggregate. The command exits 101 only because the 1.97.0 PyPI toolchain has no
`rustdoc`: **28 doctest targets fail to execute `rustdoc`**, as accepted by the
precondition. The captured baseline log is `/tmp/s/9c_impl_baseline.log`.

## 3. Step 1 — fixed-point and text-measure foundation

**Files:** `runtime/nexa-ui/src/layout.rs`, `runtime/nexa-ui/src/lib.rs`.

- Added `Lu`, storing exact 1/64-dp values in `i32`, with checked finite/range
  validation and explicit round-half-to-even conversion. Negative size inputs
  are rejected before quantization. No floating-point math is used by the
  text-measure stub after input conversion.
- Added `MetricsId`, `TextMetrics`, `TextRequest`, and `TextResult` as the
  deterministic measurement boundary. `LatinTableMetrics` is identified as
  `nexa-latin-stub/v1`; it is explicitly a stub, not a font or a production
  typography claim. It supports ASCII Latin, fixed role metrics, simple
  deterministic wrapping/newlines, and reports unsupported non-ASCII input.
- Added six tests covering the three hand-specified rounding ties, conversion
  failures, repeatability, empty text, zero-width wrapping, explicit line
  breaks, table-ID mismatch, and unsupported non-Latin input.
- Updated the Rust crate docs to distinguish the implemented 9C foundation from
  the unimplemented/blocked measure-arrange pass. The C ABI remains tree-only.
- Recorded accepted ADR/NFR/ROADMAP and 9C/9D ownership decisions additively.
  No parser, sema, HIR, MIR, C ABI, Android/iOS, or renderer code was changed.

The code, its tests, and this report section are in the same Step 1 commit.
The commit message is `feat(ui): add fixed-point and text metrics foundation`;
its exact hash is available in the branch history.

## 4. Stop condition — exact unresolved question

The following normative statements cannot all hold for the same flow child:

1. `LAYOUT_ENGINE.md` §7.3.1 says a `Column`/`Row` child is measured with the
   parent's bounded main-axis maximum. With a 20 dp root height, a
   `Spacer(size: 25 dp)` therefore has a 20 dp maximum.
2. INV-3 says every box size must lie within the constraint against which it
   was measured.
3. V-LAY-C (§13.4) requires the same `Spacer` to keep a 25 dp frame, extend
   beyond the 20 dp `Column`, and set the parent overflow flag.

**Which rule takes precedence?**

- **A — §7.3.1 / INV-3:** the child maximum is hard, so the Spacer is 20 dp;
  V-LAY-C must be revised (including its expected overflow result).
- **B — V-LAY-C / §7.5:** a fixed-size Spacer remains 25 dp and the parent
  overflows; §7.3.1 and/or INV-3 must document how such fixed children receive
  constraints that permit this.
- **Other:** provide a different consistent rule for child constraints,
  fixed sizing, and the V-LAY-C golden.

No engine or golden test for the conflicting measure/arrange behavior was
written. The initial implementation step does not choose A or B. This report
records the stop as required by the 9C-impl rules.

## 5. Tests before → after

| Check | Before code | After Step 1 |
|---|---:|---:|
| Workspace non-doc tests (`--workspace --offline --lib --tests`) | 804 passed / 0 failed / 0 ignored across 73 binaries | **810 passed / 0 failed / 0 ignored across 73 binaries** |
| `nexa-ui` library tests | 53 passed | **59 passed** (six new layout-foundation tests) |
| Doctests | 28 targets rustdoc-limited | Still rustdoc-limited; no rustdoc in 1.97.0 wheel |

Additional checks:

- `cargo test --offline -p nexa-ui --lib` — **59 passed**.
- `rustfmt --edition 2024 --check runtime/nexa-ui/src/layout.rs` — passed after
  formatting the new module.
- `cargo fmt --all -- --check` reports formatting diffs in unrelated existing
  compiler/runtime files; the workspace was not globally reformatted.
- `cargo clippy --offline -p nexa-ui --all-targets -- -D warnings` reports four
  lints in unchanged existing code in `runtime/nexa-ui/src/lib.rs` (digit
  grouping, `Key::from_str`, and `sort_by`). No unrelated cleanup was made.
- Full post-change command `cargo test --workspace --offline --lib --tests`
  exited 0 and produced the 810/0/0 aggregate. Log:
  `/tmp/s/9c_impl_after_groundwork.log`.

## 6. Remaining gaps

Because measure/arrange is blocked, none of the following is claimed complete:

- typed committed-tree input adapter and complete Layout IR output schema
  implementation/serialization;
- constraints, padding/spacing, alignment, Stack, Scroll/clipping, overflow,
  root/Fragment behavior, or responsive viewport layout;
- V-LAY-A through V-LAY-D golden tests, layout invariants, layout edge cases,
  and serialized-layout determinism tests;
- image/TextField intrinsic measurement integration, scroll-offset integration,
  or stable layout diagnostics/lints;
- benchmarks or cross-host/device verification.

OQ-LAY-02 through OQ-LAY-14 remain open except the specifically approved
OQ-LAY-05 and OQ-LAY-09 defaults; OQ-UI-20/21, 9B.1g, and Core debts were not
touched. NFR-LAY-02's production text-geometry portion remains pending 9E.

## 7. Handoff — is 9D unblocked?

**No, not for implementation against a completed producer.** 9C's ownership
boundary is decided, but the measure/arrange engine and concrete Layout IR
producer are absent until the §4 question is resolved. After that, 9C must
implement the schema and pass its tests before 9D begins. When unblocked, 9D
must consume the 9C schema losslessly and respect the iOS/Android parity note;
this report does not choose a custom/native/hybrid rendering approach.

No 9D work was started.