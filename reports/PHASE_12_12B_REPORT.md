# Phase 12B Report — PD Decisions, Release Blockers, Release Machinery Setup

> **Document status:** Phase 12B execution record (2026-12-25), built
> incrementally — one section per step commit (Hard Gate rule 5).
> **Plan:** `docs/release/PHASE_12_PLAN.md` §5.1 (12B scope), §8 (PD register),
> §11 (handoff). **Decisions:** `docs/release/PHASE_12_DECISIONS.md`.
> **Phase 12 overall status:** `INCOMPLETE` (12C–12H not started).
> **12B primary status:** assigned in §1 at completion (single status per
> Contract §15); sections below accumulate evidence.

## 1. Status (finalized at completion)

_(assigned in the closing commit)_

## 2. Baseline verification

_(commands and counts recorded in this section at completion)_

## 3. PD decisions recorded

All twelve plan decisions PD-1…PD-12 are recorded in
`docs/release/PHASE_12_DECISIONS.md` (first, docs-only commit of this
session), each with rationale and revisit criteria. Summary:

| ID | Decision | Authority |
|---|---|---|
| PD-1 | Source-only RC scope (Language Core, Backend-0 C11, nxr-core/server/mobile emulator-verified, HTTP/SQLite/async, C ABI, CLI, LSP L1+L2, agent serve read+write, NACR, package manager, Studio headless, TUI/SVG/screenshot/Web viewers; iOS/desktop/web native renderers, public registry, Wasmtime/WASI, LLVM/Cranelift, physical-device Android out) | owner-approved |
| PD-2 | “Ownership/borrowing checked safe-subset” claim; P0.1/P0.2/P0.3/P1.1 + E0920 gates explicit non-claims | owner-approved |
| PD-3 | Security-disposition standard — **BLOCKED-PD-3**, interim stricter principle recorded | needs owner sign-off before 12H |
| PD-4 | Wasmtime out of RC (MSRV 1.98 > 1.97 floor); reference sandbox + E0846 retained | owner-approved |
| PD-5 | LLVM not in Phase 12; Backend-0 (C11) is RC backend; ROADMAP corrected | owner-approved |
| PD-6 | CI/release machinery authorized as definitions + hardening; publication/signing not authorized | owner-approved |
| PD-7 | Cargo.lock normalization authorized, workspace-only, zero package change | owner-approved |
| PD-8 | No ADR renumbering; 11E final count unrecoverable, 11F delta explained as recorded | principle-applied |
| PD-9 | Devices/macOS/Windows runners unavailable — **BLOCKED-PD-9**, claims removed | factual |
| PD-10 | `nexa fmt` loss = High/RC-BLOCKER; 12B fix fail-closed; OQ-EDT-01 stays OPEN | owner-approved |
| PD-11 | No freeze-lift in 12B; 12E-2 stays blocked | owner constraint |
| PD-12 | Labelled `SB-2C4G` substitute profile for reproducibility-only benchmarks | principle-applied |

The session brief’s PD-3/PD-4/PD-5 map to plan PD-4, PD-5(LLVM), and
PD-6+PD-7+PD-10 respectively (mapping table in the decisions record).

## 4. Sandbox recipe fix

`docs/tooling/SANDBOX_RUST_SETUP.md` (§2 setup block, §2 notes, §3 CI-parity
snippet, §5 gotchas table) now requires exporting the linker override via
**both** `RUSTFLAGS` and `RUSTDOCFLAGS` for the 1.100.1 PyPI toolchain.
Root cause (observed in 12A, plan §1): rustdoc doctest compilations do not
inherit `RUSTFLAGS`; without `RUSTDOCFLAGS` doctests fail at link time with
`the self-contained linker was requested, but it wasn't found` while normal
builds pass. This closes plan item R-6 (sandbox recipe) in 12B.

## 5. `nexa fmt` comment-deletion fix (PD-10 / B-2)

**Reproduction (baseline binary, pre-fix):** input with leading `//`,
trailing `//`, and `///` doc comments → `nexa fmt sample.nx` exited **0**
and deleted all three comments (12A observation confirmed byte-for-byte).
**Root cause:** `compiler/nexa-format::format_program` prints from the
surface-neutral AST, which carries no trivia — comments never enter the
AST — and `cmd_fmt` (`compiler/nexa/src/main.rs`) never inspected the
source text before printing/writing. `format_program` has exactly one
production caller (`cmd_fmt`); LSP/agent formatting already avoids it
(ADR-0042, `nexa-edit::format_affected_region`).

**Approach decision (PD-10):** `format_affected_region` does **not** apply
as a whole-file formatter — it is a trivia-preserving region-whitespace
normalizer (preserves the token stream exactly), so it cannot canonicalize
AST printing or convert surfaces; routing whole-file `fmt` through it
would silently change the command contract. Per the brief’s fallback,
`cmd_fmt` is now **fail-closed**: after a clean parse it counts comments
via lexer token-leading trivia (`count_source_comments`, literals
excluded by construction) and, if any exist, prints
`nexa: refusing to format … would delete N comment(s) … (OQ-EDT-01)` and
exits 1 **in all modes** (in-place, `--check`, `--stdout`), leaving the
file byte-identical. Comment-free files format exactly as before. The
internal printer is unchanged; the only production caller is guarded.

**Regression tests** (`compiler/nexa/tests/cli_tests.rs`, +6): refusal
in-place (byte-identical after), refusal `--stdout` (empty stdout),
refusal `--check`, refusal for block/nested/doc comments, comment-free
formatting still canonicalizes, and `//`/`/* */` inside string literals
still format (no false positive). **Fail-before:** the three refusal
tests failed on the pre-fix binary (exit 0); **pass-after:** 6/6.
Manual repro post-fix: exit 1, file unchanged, plain file formats.
Scoped `cargo fmt -p nexa --check` and `cargo clippy -p nexa --all-targets
-D warnings` clean (Rust 1.97.0). `OQ-EDT-01` remains **OPEN** (mitigated
at the CLI boundary, not resolved — no frozen crate touched:
`nexa-format` is not frozen, but no change to it was needed either).

## 6. Release machinery setup (PD-6 / PD-7)

_(pending)_

## 7. Release documents + documentation reconciliation

_(pending)_

## 8. Tests before → after

_(pending)_

## 9. Commits

_(pending)_

## 10. Gates, limits, preserved OPEN questions

_(pending)_

## 11. Handoff to 12C

_(pending)_
