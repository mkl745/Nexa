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
| [ADR-0018](ADR-0018-performance-and-concurrency.md) | Performance Measurement Method & Thread-per-Connection Concurrency Envelope | **Accepted** (§1 superseded by [ADR-0053](ADR-0053-async-reactor-tls-websocket.md), 2026-12-30; remainder unchanged) | Phase 08–09 |
| [ADR-0019](ADR-0019-async-io-policy.md) | Async I/O Policy: Task-Level Concurrency Only, All I/O Blocking | **Superseded by [ADR-0053](ADR-0053-async-reactor-tls-websocket.md)** (13B; 2026-12-30) | Phases 08–10 |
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
| [ADR-0034](ADR-0034-core-ownership-debt-before-semantic-editing.md) | Resolve Core Ownership Safety Debt Before Semantic Editing | **Accepted for P0.1 only** (later items Proposed/gated) | Phase 10.5, Phase 11 (`ADR-0034` gate) |
| [ADR-0035 (Core)](ADR-0035-core-owned-event-transfer.md) | Owned Event Transfer on Generated-Closure Dispatch | **Accepted for P0.2 only** | Phase 10.5 (P0.2) |
| [ADR-0035 (Renderer)](ADR-0035-native-pixel-renderer-workstream.md) | Add a Native Android Pixel Renderer as an Independent Workstream *(pre-existing dual ADR-0035 number)* | **Accepted for Phase 10.5i only** | Phase 10.5i |
| [ADR-0036](ADR-0036-one-shot-ui-state-closure-cleanup.md) | One-Shot UI State Closure Environment Cleanup | **Accepted for P0.3 only** | Phase 10.5 (P0.3) |
| [ADR-0037](ADR-0037-partial-move-remainder-cleanup.md) | Partial-Move Remainder Cleanup for Static Aggregate Paths (P1.1) | **Accepted for Phase 10.5e / P1.1 only** | Phase 10.5e |
| [ADR-0038](ADR-0038-owned-reassignment-drop-before-write.md) | Drop Initialized Owned Values Before Supported Reassignment (P1.2) | **Accepted for Phase 10.5f / P1.2 only** | Phase 10.5f |
| [ADR-0039](ADR-0039-ordinary-owned-clone.md) | Ordinary `.clone()` for Supported Owned Types (P2) | **Accepted for Phase 10.5g / ordinary `.clone()` only** | Phase 10.5g |
| [ADR-0040](ADR-0040-noncopy-state-update.md) | Bounded Non-Copy `State::update` (Phase 10.5h / 9B.1g) | **Accepted for Phase 10.5h / non-Copy `State::update` only** | Phase 10.5h / 9B.1g |
| [ADR-0041](ADR-0041-agent-api-protocol-and-context-budgets.md) | Agent API Protocol, Versioned Schemas, and Context-Efficient Query Budgets | **Accepted (Phase 11A design)** | Phase 11 (W1, W2 / 11B) |
| [ADR-0042](ADR-0042-semantic-editing-and-source-preservation.md) | Semantic Editing Contract, Comment Preservation, and ADR-0034 Core Write Gates | **Accepted (Phase 11A design)** | Phase 11 (W3 / 11D) |
| [ADR-0043](ADR-0043-nacr-stages-partial-builds-and-repair-audit.md) | NACR Recovery Stages A–E, Closed Partial Build States, and Reversible Repair Audit | **Accepted (Phase 11A design)** | Phase 11 (W4 / 11C) |
| [ADR-0044](ADR-0044-package-lockfile-v2-and-registry-trust-model.md) | Package Lockfile v2, Registry Protocol Trust Model, and Design-Only Registry Boundary | **Accepted (Phase 11A design)** | Phase 11 (W5, W6 / 11E) |
| [ADR-0045](ADR-0045-lsp-dap-profiler-honest-capability-staging.md) | Staged LSP 3.17/3.18, Honest Debug-Info Boundary, and Profiler Capability Honesty | **Accepted (Phase 11A design)** | Phase 11 (W7 / 11F) |
| [ADR-0046](ADR-0046-plugin-sandboxing-capabilities-and-revocation.md) | Wasm Component Model Plugin Sandboxing, Capability Broker, and Fail-Closed Revocation | **Accepted (Phase 11A design)** | Phase 11 (W9 / 11G) |
| [ADR-0053](ADR-0053-async-reactor-tls-websocket.md) | Async Reactor (epoll/kqueue), TLS Termination in HTTP Server, Minimal WebSocket (RFC 6455) — supersedes ADR-0019, ADR-0018 §1 | **Accepted — full 13B scope** (2026-12-30, PD-28; covers 13B reactor + TLS + WS + impl-5 closure; kqueue unverified per PD-17; no claim beyond 13B) | Phase 13 (13B) |
| [ADR-0054](ADR-0054-tls-termination-impl2.md) | TLS termination in `nexa-http` behind the `tls` feature (system OpenSSL via `nexa-tls`); fail-closed startup; blocking-worker handshakes; zero new unsafe sites (PD-20) — amendment to ADR-0053 | **Accepted for 13B-impl-2 scope only** (TLS termination slice; impl-3…5 not authorized) | Phase 13 (13B) |
| [ADR-0055](ADR-0055-pending-future-timer-suspension.md) | Nexa-level pending future via timer-backed suspension (`nxr_async::sleep` → suspending await child; pump-turn deadline advance; C timer frame) — 13C-pending-future, impl-1 | **Accepted — impl-1 scope only** (2026-12-29, PD-29; timer-suspension slice; acceptance does not extend beyond impl-1) | Phase 13 (13C-pending-future) |
| [ADR-0056](ADR-0056-handler-new-async-enablement.md) | `Handler::new_async` enablement — frame construction for rule-H closure expr fns returning `Ty::Future(_)`; E0801 removed for handler frames under `provides_ui()` profiles only; `nxr-core` unchanged — 13C-pending-future, impl-2 | **Accepted — impl-2 scope only** (2026-12-29; PD-30 applied, PD-32 recorded) | Phase 13 (13C-pending-future) |
| [ADR-0047](ADR-0047-p0-1-enum-match-evidence-completion.md) | Core debt P0.1 enum-match ownership evidence completion | **Accepted for 13A-impl-1 / P0.1 only** (2026-12-27, owner) | Phase 13 (13A) |
| [ADR-0048](ADR-0048-p1-1-projected-reinitialization.md) | Core debt P1.1 static projected reinitialization (bounded shape set) | **Accepted for 13A-impl-2 / P1.1 only** (2026-12-27, owner) | Phase 13 (13A) |
| [ADR-0049](ADR-0049-p0-3-closure-capture-partial-moves.md) | Core debt P0.3 one-shot state closure environment cleanup | **Accepted for 13A-impl-3 / P0.3 only** (2026-12-27, owner) | Phase 13 (13A) |
| [ADR-0050](ADR-0050-p0-2-dispatch-site-owned-transfer.md) | Core debt P0.2 dispatch-site owned transfer (callee cleanup registration) | **Accepted (2026-12-26) — 13A-impl-4 scope only** | Phase 13 (13A) |
| [ADR-0051](ADR-0051-textfield-value-sync.md) | TextField two-way sync — `ValueNotWritten` write-then-dispatch + one-shot resolution map | **Accepted (2026-12-26) — 13C-textfield item only** | Phase 13 (13C-textfield) |
| [ADR-0052](ADR-0052-displaylist-v2-transition-contract.md) | DisplayList v2 (additive `PushTransform`/`PopTransform`/`PushOpacity`/`PopOpacity`; permille scopes; inverse-mapped hit testing) | **Accepted (2026-12-26) — 13C-animations item only** | Phase 13 (13C-animations) |
| [ADR-0057](ADR-0057-send-classification-scope-ui-executor.md) | `Send` classification scope — single-threaded UI task confinement; E0603 unchanged; X-29 unchanged (OPEN); Option C (narrow handoff predicate) designed, unscheduled; Option B post-13C — 13C-pending-future | **Accepted — docs-only ratification** (2026-12-29, PD-31; scope decision only; X-29 remains OPEN; authorizes no code) | Phase 13 (13C-pending-future) |
| [ADR-0058](ADR-0058-web-renderer-canvas2d-pull.md) | Web renderer (13D): Canvas 2D + DOM native-leaf overlay; pull (command-buffer) boundary; JS painter; zero new dependencies; zero new unsafe sites | **Accepted — 13D-impl-1 scope only** (2026-12-29, owner; PD-36/PD-37/PD-38 as applicable) | Phase 13 (13D) |
| [ADR-0059](ADR-0059-wasm-toolchain-boundary.md) | WASM toolchain boundary (13D): `wasm32-unknown-unknown` via 1.97.0 wheel locally (CI: rustup target on pinned 1.100.1, or 1.97.0 wasm leg); raw safe exports; no wasm-bindgen/web-sys; no new crates | **Accepted — 13D-impl-1 scope only** (2026-12-29, owner; PD-36/PD-37/PD-38 as applicable) | Phase 13 (13D) |
| [ADR-0060](ADR-0060-web-text-port-per-cluster.md) | Web text port (13D): per-cluster Canvas `fillText` over the Latin/Greek/Cyrillic subset at engine positions; everything else is a labelled `TextPlaceholder` + diagnostic (fail-closed); no re-shaping | **Accepted — 13D-impl-1 scope only** (2026-12-29, owner; PD-36/PD-37/PD-38 as applicable) | Phase 13 (13D) |
| [ADR-0061](ADR-0061-linux-display-subsystem-x11-first.md) | Linux desktop display subsystem (13F): X11-first (core protocol + MIT-SHM, `x11rb` proposal; XPutImage fallback); Wayland documented as a gated follow-up; headless Xvfb CI smoke; window decorations are a non-claim | **Accepted — 13F-impl-1 scope only** (2026-12-31, owner; PD-45…PD-47) | Phase 13 (13F) |
| [ADR-0062](ADR-0062-linux-rendering-backend-software.md) | Linux desktop rendering backend (13F): software (CPU) rasterization to an integer framebuffer; hand-written rect painter; **no GPU claim**; `tiny-skia` rejected for v1; optional zero-dep placeholder posture (Alternative F) | **Accepted — 13F-impl-1 scope only** (2026-12-31, owner; PD-45…PD-47) | Phase 13 (13F) |
| [ADR-0063](ADR-0063-linux-text-pipeline.md) | Linux desktop text pipeline (13F): 9E-measured shaped runs rasterized from the bundled faces via `swash` (proposal; PD-7); Latin/Greek/Cyrillic LTR closed subset; everything else labelled `TextPlaceholder` (fail-closed); no font substitution; no AT-SPI claim v0.1; no pixel/rasterization parity | **Accepted — 13F-impl-1 scope only** (2026-12-31, owner; PD-45…PD-47) | Phase 13 (13F) |
