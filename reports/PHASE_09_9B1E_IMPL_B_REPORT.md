# Nexa Phase 09 9B.1e-impl-b Report — Wire Drop Fn into State::set

## 1. Executive Summary

Session started after provisioning the requested Rust 1.97.0 toolchain and verifying the 662/0 baseline. Part A resolutions are complete and committed before implementation changes. Implementation and verification remain in progress.

## 2. Session Status

INCOMPLETE

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: passed.
- `cargo test --workspace --lib --tests`: baseline 662 passed / 0 failed (61 test-result summaries).
- Baseline verified (662/0): yes.

## 4. Part A — 5 Design Resolutions

- Q1 (drop order): accepted default — drop the previous initialized value before copying the incoming owned value into the slot. MIR provides a materialized incoming temporary, so it remains available throughout the old-value destructor.
- Q2 (slot teardown): accepted default — defer slot teardown to 9B.4. This session makes no claim of leak-free State lifetime or final slot-value destruction.
- Q3 (destructor reentrancy): accepted default — same-slot access during drop panics, including reads and writes; access to other slots remains independent. The runtime marks the slot as dropping before invoking user cleanup.
- Q4 (Mutex<T>): accepted default — no Mutex payload support is added; the existing recursive E0920 gate remains the boundary. OQ-UI-18 remains open and `needs_drop` is not changed.
- Q5 (non-Copy move transfer): accepted default — pass `&_tmp` to `nx_ui_state_write_drop`; runtime drops the previous slot value then copies the temp into the slot; MIR move state suppresses local cleanup of the transferred temporary.
- Any BLOCKED: no.

---

Implementation sections will be completed as the work proceeds.
