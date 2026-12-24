# Architecture Decision Records (ADRs)

This directory records major architectural decisions for **Nexa** made during Phase 01 and updated through subsequent phases.

## Lifecycle States
- **Accepted** — Committed architectural direction for current roadmap.
- **Accepted (Conditional)** — Direction selected, subject to an explicit bounded experiment/provisioning gate documented in the ADR.
- **Proposed** — Under active evaluation.
- **Superseded** — Replaced by a newer ADR (never deleted; link to successor).

## Index

| ADR | Title | Status | Primary Phase Impact |
|---|---|---|---|
| [ADR-0001](ADR-0001-implementation-language.md) | Compiler & Toolchain Implementation Language | **Accepted** (Rust `1.100.1`; C23 inactive contingency) | Phases 02–06 (`OQ-1`) |
| [ADR-0002](ADR-0002-dual-surface-syntax-model.md) | Dual-Surface Syntax (Compact & Pro) Over Single Canonical IR | **Accepted** | Phases 02–04 |
| [ADR-0003](ADR-0003-compiler-backend-strategy.md) | Tiered Compiler Backend Strategy (C11/C23 → Cranelift → LLVM) | **Accepted** | Phases 05, 12 |
| [ADR-0004](ADR-0004-memory-and-ownership-model.md) | Staged GC-Free Ownership & Memory Model **(v2 Post-Exp 2B)** | **Accepted — `OQ-2` Design Gate Cleared** | Phases 02, 04 |
| [ADR-0005](ADR-0005-error-handling-model.md) | Explicit `Result`/`Option` Error Handling & Abort Panics | **Accepted** | Phases 02, 04, 07 |
| [ADR-0006](ADR-0006-runtime-profile-architecture.md) | Modular Native AOT Runtime Profiles (No Embedded JS VM) | **Accepted** | Phases 05, 08–09 |
| [ADR-0007](ADR-0007-interop-and-nidl-strategy.md) | C-ABI-First Interop, NIDL Contracts & Rejection of Auto-Translation | **Accepted** | Phase 07 |
| [ADR-0008](ADR-0008-ui-rendering-strategy.md) | Hybrid UI Rendering Over Canonical Layout IR (Android-First) | **Accepted (Conditional — `OQ-3` cleared 2026-12-19)** | Phases 09–10 |
| [ADR-0009](ADR-0009-agent-safety-and-auto-recovery.md) | Four-Tier Auto-Recovery Policy & Reversible Agent Edits | **Accepted** | Phases 03–04, 11 |
| [ADR-0010](ADR-0010-query-based-incremental-compilation.md) | Salsa-Style Incremental Query Engine & Sandboxed Build Policy | **Accepted** | Phases 04, 06, 11 |
| [ADR-0011](ADR-0011-concurrency-model.md) | Stackless Async/Await & Structured Concurrency *(updated v2)* | **Accepted** | Phase 08 |
| [ADR-0012](ADR-0012-backend-mvp-vertical-slice.md) | First Backend Vertical Slice (HTTP/1.1 + SQLite Notes API) | **Accepted** | Phase 08 |
| [ADR-0013](ADR-0013-rust-toolchain-provisioning.md) | Rust Toolchain Provisioning & Pinning (`1.100.1`) | **Accepted (Policy Complete; Binary Gate Pending in Sandbox)** | Phases 03–12 (`OQ-1`) |
| [ADR-0014](ADR-0014-android-ndk-experiment-9a-protocol.md) | Android NDK r30 Provisioning & Experiment 9A Protocol | **Accepted Protocol — `OQ-3` resolved 2026-12-19 (Exp 9A measurements unexecuted)** | Phase 09 (`OQ-3`) |
| [ADR-0015](ADR-0015-package-resolver-and-mirror-format.md) | Package Resolver (PubGrub) & `nexa-index/v1` Mirror Format | **Accepted — `OQ-4` Design Gate Cleared** | Phase 11 (`OQ-4`) |
| [ADR-0016](ADR-0016-phase-08-implementation-deviations.md) | Phase 08 Implementation Deviations (no reactor, hand-written JSON traits, direct SQLite FFI, TLS not terminated in-server, systemd packaging) | **Accepted** | Phase 08–09 |
| [ADR-0017](ADR-0017-toolchain-policy.md) | Toolchain Policy: pinned `1.100.1` is authoritative, `1.97` is the MSRV floor, CI runs both | **Accepted** | Phases 03–12 (`OQ-1`) |
| [ADR-0018](ADR-0018-performance-and-concurrency.md) | Performance Measurement Method & Thread-per-Connection Concurrency Envelope | **Accepted** | Phase 08–09 |
| [ADR-0019](ADR-0019-async-io-policy.md) | Async I/O Policy: Task-Level Concurrency Only, All I/O Blocking | **Accepted** | Phases 08–10 |
| [ADR-0020](ADR-0020-erased-escaping-closures.md) | Erased Escaping Closures for `Handler<E>` | **Accepted** | Phase 09 (9B.2) |
| [ADR-0021](ADR-0021-composed-props-and-empty-pager.md) | Composed Props (borrow across element sites, child-owned `take`/`children` storage) and the Empty Pager guard | **Accepted** (Q1, Q3 implemented; Q2 implementation BLOCKED) | Phase 09 (9B.6a-spec) |
| [ADR-0022](ADR-0022-async-fn-lowering-and-ui-spawn-emission.md) | Async Function Lowering and `ui::__spawn` Emission (narrow HIR exception for `__ctx`) | **Accepted** | Phase 09 (9B.5b) |
| [ADR-0023](ADR-0023-layout-model-and-cross-host-parity.md) | Layout Model (restricted flex-like, in-house, integer `LU` fixed-point) and Cross-Host Layout Parity | **Accepted** (as-is; implementation has a documented stop condition) | Phase 09 (9C-impl) |
| [ADR-0024](ADR-0024-render-tree-and-hybrid-presentation.md) | Value-Based Render Tree (Scene), Platform-Agnostic Display List, and Hybrid Presentation with Native Leaf Slots | **Proposed** (design only; acceptance pending) | Phases 09–10 (9D) |
| [ADR-0025](ADR-0025-shared-harfbuzz-text-pipeline.md) | Shared HarfBuzz Text Pipeline and Host-Draws-Measured-Glyphs (resolves OQ-LAY-02) | **Proposed** (design only; acceptance pending) | Phase 09 (9E) |
| [ADR-0026](ADR-0026-runtime-theme-tokens-no-source-style-syntax.md) | Runtime Theme Tokens and No Source-Level Style Syntax in MVP 4 (resolves OQ-RND-01) | **Proposed** (design only; acceptance pending) | Phase 09 (9E) |
| [ADR-0027](ADR-0027-semantics-ir-and-a11y-requirement-wording.md) | Semantics IR Beside the Layout IR, and the NFR-A11Y-01 Wording Revision (resolves OQ-RND-02) | **Proposed** (design only; acceptance pending) | Phase 09 (9E) |
| [ADR-0028](ADR-0028-vendored-rustybuzz-text-shaper.md) | Text Shaper Delivery: Vendored Pure-Rust `rustybuzz` (HarfBuzz Port) (resolves OQ-TXT-02) | **Proposed** (experiment complete; acceptance pending) | Phase 09 (9E) |
| [ADR-0029](ADR-0029-navigation-stack-and-deterministic-animation-timing.md) | Value-Based Navigation Stack and Deterministic Fixed-Point Animation Timing | **Proposed** (design only; acceptance pending) | Phase 09 (9F) |
| [ADR-0030](ADR-0030-narrow-freeze-exception-clippy-remediation.md) | Narrow Freeze Exception: Clippy `-D warnings` Remediation in Frozen Front-End Crates (7 lints only) | **Accepted** | Hygiene Fix 2 |
| [ADR-0031](ADR-0031-preview-trust-model-and-mandatory-mode-labelling.md) | Preview Trust Model and Mandatory Mode Labelling (`nexa.preview.provenance/v1`) | **Accepted (Phase 10 W1 design)** | Phase 10 (10A/W1) |
| [ADR-0032](ADR-0032-shared-preview-contract.md) | Shared Preview Contract — One Pipeline, Declared Subset (`nexa.preview.subset/v1`), Deterministic Envelope | **Accepted (Phase 10 W1 design)** | Phase 10 (10A/W1, W2–W7) |
| [ADR-0033](ADR-0033-preview-sandbox-boundary-and-resource-limits.md) | Preview Sandbox Boundary and Deterministic Resource Limits | **Accepted (Phase 10 W1 design)** | Phase 10 (10A/W1, W2/W4/W5/W7) |
