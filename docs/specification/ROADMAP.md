# Nexa 12-Phase Engineering Roadmap

> **Document Status:** Phase 01 Baseline (2026-12-16)  
> **Current Position:** **Phase 01** (Active — Research, Architecture, Specs, Baseline Audit).  
> **Rule:** No phase may be declared complete without passing its concrete exit criteria and publishing `reports/PHASE_XX_REPORT.md` with honest verification evidence. No timeline dates are fabricated; durations depend on team size and toolchain provisioning.

---

## Dependency Graph

```text
Phase 01 (Arch & Specs)
   │
   ▼
Phase 02 (Formal Lang Spec + Ownership/Syntax Spikes)
   │
   ▼
Phase 03 (Lexer, Dual-Surface Parser, Lossless CST, AST, Formatter)
   │
   ▼
Phase 04 (Name Res, Type System, Ownership Check, Diagnostics)
   │
   ▼
Phase 05 (HIR, MIR, C Backend -> Native Exec; opt. Cranelift)
   │
   ▼
Phase 06 (nexa.toml, CLI, Local Build Graph, Test Harness) ═══► [MVP 1 GATE]
   │
   ├────────────────────────────────────────────┐
   ▼                                            ▼
Phase 07 (C ABI, NIDL v0.1, Python/WASM)   Phase 08 (nxr-async, nxr-server, Backend Slice)
   │  ═══► [MVP 2 GATE]                         │  ═══► [MVP 3 GATE]
   │                                            │
   └────────────────────┬───────────────────────┘
                        ▼
                 Phase 09 (Layout IR, Hybrid UI, Android NDK 16KB)
                        │
                        ▼
                 Phase 10 (TUI, SVG, Web Viewer, Studio Shell) ═══► [MVP 4 GATE]
                        │
                        ▼
                 Phase 11 (Agent API, Auto-Recovery, LSP 3.17/3.18, Pkg Mgmt)
                        │
                        ▼
                 Phase 12 (LLVM Opt Backend, Fuzzing, Security Audit, Hardening, v0.1 Release)
                                                              ═══► [MVP 5 / v0.1 GATE]
```

*(Note: Phase 07a C ABI + NIDL SQLite wrapper precedes Phase 08's SQLite driver; Phase 10a headless TUI/SVG preview can start in parallel with Phase 09 Android integration once Layout IR is frozen.)*

---

## Phase-by-Phase Objectives & Exit Criteria

| Phase | Core Objective | Key Deliverables | Hard Prerequisites / Open Experiments | Exit Criteria (Acceptance Gate) |
|---|---|---|---|---|
| **01** | Research, feasibility, product definition, master architecture | `docs/architecture/*`, `docs/specification/*`, `docs/decisions/ADR-0001..0012`, `poc/dual_surface_spike.py`, `reports/PHASE_01_REPORT.md` | Current sandbox audit (`gcc` present; `rustc`/`llvm` absent) | All 15 workstreams documented; ADRs record alternatives & rationale; Phase 1 stop-condition checklist signed off |
| **02** | Formal language specification (Core v0.1) | EBNF grammar (Compact + Pro), lexical spec, keyword reservation table, canonical AST/HIR schema, type inference rules, formal parameter-mode ownership rules (`borrow`/`mut`/`take`), error semantics, edition policy | **Bounded Exp 2A:** Provision Rust toolchain decision (CI/sandbox) vs C23 fallback (`ADR-0001`). **Bounded Exp 2B:** Ownership soundness walkthrough on linked-list/iterator/closure cases (`ADR-0004`) | Ambiguity-free grammar check; complete formal spec covering every MVP 1 construct; 30+ canonical Compact/Pro spec examples |
| **03** | Lexer, dual-surface parser, CST/AST, formatter | `nexa-syntax` (lossless green/red CST, trivia preservation, error recovery producing `Error` nodes), `nexa fmt --surface compact\|pro`, golden syntax tests | Exp 2A resolved | Parses all spec examples; error-recovery suite never panics on malformed/truncated inputs; Compact↔Pro round-trip preserves AST |
| **04** | Name resolution, type checker, staged ownership checker | `nexa-resolve`, `nexa-ty`, `nexa-borrow` (move/init/borrow-mode checks), `nexa-diag` (terminal + JSON schemas), Salsa-style query wrapper | Phase 03 green | ≥50 negative diagnostic tests match exact codes & spans; editing fn body preserves unrelated fn type queries (incremental firewall test) |
| **05** | HIR, MIR, and native compilation | `nexa-hir`, `nexa-mir` (CFG, explicit drops, monomorphization), `nexa-codegen-c` (C11/C23 safe emitter → host `gcc`/`clang`), `nxr-core` v0.1, optional `nexa-codegen-cranelift` | Phase 04 green; C11 UB rules defined (checked overflow, strict aliasing, init) | Standalone native ELF executables pass differential output tests + ASan/UBSan clean; `hello`, `fib`, `wordcount`, `result_parser` run |
| **06** | Build system, CLI, manifest & MVP 1 release gate | `nexa.toml` / `nexa.lock` schema, `nexa` CLI (`new/check/build/run/test/fmt`), incremental cache, reproducible `SOURCE_DATE_EPOCH` builds, CI workflow | Phase 05 green | **MVP 1 GATE:** Fresh clone builds & runs 5 examples + Compact/Pro equivalence + negative tests via single documented command |
| **07** | Interop, NIDL v0.1 & adapter foundations | `nexa-nidl` parser/generator (`.nidl` → Nexa + `.h` + `_Static_assert`), C ABI export/import, SQLite & Python `ctypes` demos, WASI 0.3 component adapter PoC | **Bounded Exp 7A:** Measure Wasmtime availability & NIDL↔WIT mapping fidelity | Round-trip C↔Nexa & Python→Nexa demos pass ASan/leak checks (10k iterations); unsupported C++ semantics explicitly rejected with diagnostics |
| **08** | Modular runtime & backend vertical slice | `nxr-async` (Linux `epoll` + cancellation), `nxr-server` (HTTP/1.1, router, middleware, JSON codec, config/secrets, SQLite driver, `/healthz`, graceful shutdown), reference CRUD app + `Dockerfile` | Phase 07a SQLite NIDL ready | **MVP 3 GATE:** Integration suite passes (CRUD, validation, SQLi parameterization, body limits, drain shutdown); honest load benchmark recorded |
| **09** | Declarative UI engine & Android MVP | `nexa-ui` DSL + Layout IR + Vector Scene Graph, `nxr-mobile` (Kotlin host shell + JNI + hybrid native views/canvas), 16 KB ELF alignment, accessibility/RTL baseline | **Bounded Exp 9A:** Android SDK/NDK r28+/r30+ & emulator provisioning; HarfBuzz vs Android text shaping check | Validated APK passes `readelf -l` 16 KB alignment & runs sample interactive app on API 35+ (or explicitly flagged *unverified on device*) |
| **10** | Preview systems & Nexa Studio foundation | `nexa-preview-tui`, `nexa-preview-svg`, local Web Viewer (WebSocket snapshot + component inspector), fixture/mock I/O harness, initial Studio architecture | Phase 09 Layout IR frozen | **MVP 4 GATE:** Golden TUI & SVG snapshots pass headlessly in CI; fixture swap updates rendered state identically in TUI/SVG/Web |
| **11** | Agent API, auto-recovery, LSP & package v0.1 | `nexa-agent` (JSON-RPC/stdio, bounded slice queries), Tier 0–3 repair policy engine + reversible patch audit log, `nexa-lsp` (LSP 3.17 core + 3.18 inline/format), PubGrub/MVS resolver prototype & local mirror | Phase 04–06 stable diagnostics & AST IDs | **MVP 5 GATE:** Rollback restores 100% identical bytes; Tier 3 auto-apply strictly blocked; LSP verified with headless protocol test client |
| **12** | Hardening, security & v0.1 source release | Continuous fuzzing (lexer/parser/NIDL/HTTP/JSON), threat-model audit, build/reproducibility & supply-chain gates (audit/deny, SBOM, checksums; SLSA/Sigstore design), Backend-0 (C11) is the RC backend, compat matrix | Release-owner PD decisions recorded (`docs/release/PHASE_12_DECISIONS.md`); **LLVM backend is post-RC (PD-5)** — an LLVM 22/23 SDK in release CI is a prerequisite for that later workstream, not Phase 12 | All security P0/P1 findings dispositioned per the signed standard (PD-3); perf benchmarks executed on recorded hardware profiles; reproducible build verified (independent rebuild status stated honestly) |

---

## Key Architectural Gates (Stop-Conditions Before Proceeding)

1. **Before Phase 02 → Phase 03:** Resolve `ADR-0001` sandbox vs. CI toolchain (Rust vs. C23 bootstrap).
2. **Before Phase 04 → Phase 05:** Validate `ADR-0004` staged ownership rules against real data-structure ergonomics (no hidden soundness holes or borrow-checker dead ends).
3. **Before Phase 07 → Phase 08:** Freeze NIDL v0.1 memory-transfer vocabulary so `nxr-server`'s SQLite driver doesn't hand-roll unsafe JNI/C glue.
4. **Before Phase 09 → Phase 10:** Freeze the Layout IR schema so TUI, SVG, Web Viewer, and Android renderers consume the same canonical tree. **9C is the schema producer; 9D and Phase 10 are consumers.** 9D MUST NOT change the schema without a documented reason.
5a. **Before Phase 09 Layout is accepted (9C):** Record cross-host layout parity as `NFR-LAY-01` and `NFR-LAY-02`. **OQ-LAY-01 is resolved:** embedded HarfBuzz is the 9E target; 9C uses a deterministic Latin-only table behind `TextMetrics`, and production text geometry remains pending 9E. `NFR-LAY-01` box-model parity applies unconditionally in 9C. See `docs/ui/LAYOUT_ENGINE.md` §8.3 and `reports/PHASE_09_9C_IMPL_REPORT.md` for implementation status. **Gate 5a update (9E-design, 2026-12-19):** the metrics source is decided (ADR-0025); OQ-LAY-02 is resolved; text-geometry parity remains pending 9E-impl verification, so gate 5a keeps its text clause open while the box-model clause stays as recorded.

**9D rendering constraint (not a design decision):** The later custom/native/hybrid rendering choice MUST preserve the iOS/Android parity constraint. Native controls whose platform layout/text metrics determine geometry break `NFR-LAY-01`/`NFR-LAY-02` even with a shared layout engine. The rendering approach is intentionally left for 9D.

**9D design status (additive, 2026-12-19):** `docs/ui/RENDERING_ARCHITECTURE.md` and ADR-0024 (Proposed) record the rendering architecture: a pure, value-based render tree (Scene) over the 9C Layout IR, a platform-agnostic display list, hybrid presentation with native leaf slots that never determine geometry, an event/input contract feeding 9B.4 dispatch, and an accessibility-semantics foundation. **No Layout IR schema change is proposed.** The structural (non-text) 9D-impl slice is unblocked; text-bearing rendering and all visual output are gated on 9E (paint values and the text port), and OQ-LAY-02 remains OPEN. Open 9D questions are `OQ-RND-01`–`OQ-RND-10` in that document's §13.

**9E design status (additive, 2026-12-19):** `docs/ui/GRAPHICS_TYPOGRAPHY.md`, `docs/ui/ACCESSIBILITY.md`, and ADR-0025/0026/0027 (Proposed) record the graphics, typography, and accessibility design. Resolved: **OQ-LAY-02** (the host draws the engine's measured glyph runs), **OQ-RND-01** (paint values come from a runtime theme table; the source language gains no style syntax), **OQ-RND-02** (accessibility data lives in a Semantics IR keyed by Layout IR identity, and NFR-A11Y-01's wording was revised accordingly), plus OQ-RND-03/06/08/09 at the model level. **No Layout IR schema change and no parser/sema/HIR change** are proposed. Text geometry parity now has a decided architecture (one embedded HarfBuzz pipeline, digest `MetricsId`, bundled font stack) but is still **unverified**: 9E-impl is now unblocked on both 9E-design findings: **OQ-TXT-01** is delivered (9C's additive `TextMeasureLog`, `runtime/nexa-ui/src/layout.rs`) and **OQ-TXT-02** is resolved to the vendored pure-Rust HarfBuzz port (`rustybuzz` 0.20.1 + pinned closure in `vendor/text-shaper`, ADR-0028; measured +548 KiB `.text` size-optimized / +703 KiB default release, no NDK, no `unsafe` exception). What remains before parity is claimed: bundling the font stack (OQ-TXT-03/04/05), wiring the shaper into `nexa-ui`, arm64/iOS size measurement, and Android/iOS verification (Tier 2/Tier 3).

**9E-followup status (additive, 2026-12-19):** the four 9E-design findings are closed (`reports/PHASE_09_9E_FOLLOWUP_REPORT.md`): OQ-TXT-01 is delivered as an additive 9C measurement log; OQ-TXT-02 is resolved to the vendored pure-Rust HarfBuzz port (ADR-0028); OQ-RND-01's deferral is confirmed; and NFR-A11Y-01 takes the "not MVP 4" option for the fields with no source trigger. **OQ-RND-01 deferral, restated so no reader has to infer it:** in MVP 4 an app **cannot brand itself** — no source-level style syntax, no custom theme loading, no per-app palette; every app draws with the built-in `nexa-*` themes the host selects (ADR-0026 decisions 1–3). The deferred increment keeps exactly ADR-0026 decision 7's scope: one additive token-reference property on primitives, a `UI_LANGUAGE.md` §4.7 signature change with Compact and Pro equivalence pairs, sema validation, and probably HIR property lowering — **frozen-stage work that needs explicit approval and is not started**. Revisit triggers: a product requirement for brand colour, a third-party app needing to match a brand, or the theme-table loader (OQ-GFX-02) landing in 9G. Nothing about OQ-RND-01 is open.

**Phase 10 & Phase 10.5 status (additive, 2026-12-24):** Phase 10 preview/Studio prototype (`10A`–`10F`) and Phase 10.5 Core ownership bounded slices (`10.5A`–`10.5H`, `10.5J`) are completed on `main` (`2e24431`, PR #45), with retained fail-closed gates and limitations documented in `docs/release/KNOWN_LIMITATIONS.md` and `docs/compiler/CORE_DEBT_PLAN.md`.

**Phase 11A design status (additive, 2026-12-24):** Phase 11A-design opened Phase 11 (Agent Intelligence, Auto-Recovery, Packages, and Ecosystem) as design-only (`reports/PHASE_11_11A_DESIGN_REPORT.md`). Normative specifications delivered: `docs/tooling/AGENT_API.md`, `docs/tooling/SEMANTIC_EDITING.md`, `docs/compiler/RECOVERY_ENGINE.md`, `docs/tooling/PACKAGE_MANAGER.md`, `docs/tooling/REGISTRY_SECURITY.md` (design-only; no public registry created/operated), `docs/tooling/LSP_DEBUGGER_PROFILER.md`, `docs/tooling/PLUGIN_SECURITY.md`, extended `docs/specification/COMPATIBILITY_STRATEGY.md`, dependency-ordered sub-milestone plan `docs/architecture/PHASE_11_PLAN.md` (11A–11H), and `ADR-0041`–`ADR-0046`. Read-only Phase 11 surfaces are unblocked under `ADR-0034`; semantic editing and agent writes remain gated by `ADR-0009` and `ADR-0034` Core ownership boundaries. Frozen parser/sema/HIR crates and existing OPEN OQs are untouched.

5. **Before Phase 12 Release:** Independent security review of `unsafe`/FFI, HTTP parser limits, NIDL bounds checks, and supply-chain signing.
