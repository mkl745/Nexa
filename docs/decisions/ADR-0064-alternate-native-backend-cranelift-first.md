# ADR-0064: Alternate native backend (Backend-1) — Cranelift-first, LLVM as gated follow-up; opt-in `--backend=` flag; Backend-0 stays default (Phase 13G)

- **Status:** **Accepted — 13G-impl-1 scope only** (2026-12-31, owner pre-approval commission; PD-49). G1: Cranelift-first ratified; G2: backend = Cranelift, `--backend=cranelift` opt-in, LLVM follow-up NOT commissioned. Piecewise acceptance per 13A–13F precedent; **no carryover beyond impl-1** — impl-2+ require their own commissions. (Previously: Proposed, 2026-12-31 design session.)
- **Date:** 2026-12-31 (UTC)
- **Related:** `docs/architecture/PHASE_13_13G_ALTERNATE_BACKEND_DESIGN.md` (§3, §4); ADR-0003 (tiered backend strategy); ADR-0065 (dependency set + vendoring); ADR-0066 (interface/ABI); ADR-0067 (optimization scope); plan §5.13G/§9.4; PD-5 (historical); PD-48 (this session's PD-5 revisit record); PD-7 (dependency sign-off gate); PD-46 (vendoring recipe); PD-47 (CI posture pattern)
- **Resolves (proposed):** which alternate backend Backend-1 is, and the flag/default posture
- **Does not resolve:** dependency set details (ADR-0065); the CLIF lowering ABI specifics (ADR-0066); pass pipeline (ADR-0067); acceptance; impl commission; any performance question

## Context

- Plan §5.13G requires the choice to be recorded in an ADR "requiring PD-5 revisit and owner approval before any code" — PD-48 records the revisit this session; **owner approval is still pending** (this ADR is Proposed).
- PD-5 (12B): "llvm/Cranelift are post-RC; **13G requires its own ADR and PD-5 revisit** before any backend work." Preserved verbatim; PD-5 is **not** rewritten — PD-48 adds the revisit additively.
- Feasibility evidence (report §4 / design §4, all 2026-12-31):
  - **Cranelift path is locally feasible end-to-end**: scratch crate path-wired to `wasmtime v51.0.0` (cranelift-codegen **0.138.0**, `rust-version = 1.97.0`) + pinned external closure (codeload 200) built and **JIT-ran** a constant-return function on this host with **Rust 1.97.0** (`isa=x64`, `jit_answer=42`). No system dependency; no apt; no network beyond GitHub. Deps provenance findings: `libm 0.2.16` lives in `rust-lang/compiler-builtins` (tag `libm-v0.2.16` → commit `dfd2203a4d6110820ad7bb65cafe1bf331a03a3d`), not in `rust-lang/libm` (max 0.2.11); `heck 0.5.0` has no tags anywhere (commit-pin `070693322aee…`); `memmap2` home is now `RazrFalcon/memmap2-rs` (tag `v0.9.11`); `allocator-api2 ≥ 0.2.18` needs `--cap-lints=warn` on path-vendored builds (registry builds get it automatically).
  - **LLVM path is locally impossible**: no `llvm-config`; not root (uid 1001); apt lists empty; Debian repos unreachable; `inkwell 0.11.0` still needs **system** LLVM at build time; the canonical `llvm-sys` repo answers 404 on GitHub (only forks answer, e.g. `tari/llvm-sys.rs` `v221.1.1`); crates.io TLS-EOF. CI provisionability on `ubuntu-latest` is *assumed but unverified* (image ships clang 16/17/18).
  - **Fresh-cranelift line boundary:** `wasmtime v52.0.1` requires **Rust 1.98.0** > our 1.97.0 floor → excluded; `v51.0.0` (0.138.0) and `v50.0.0` (0.137.0) are the 1.97.0-clean lines. Pin proposal: **v51.0.0**.
- Backend-0 (C11) remains the RC backend (plan exit gate; non-goals). Nothing in this ADR moves any default.

## Decision (Proposed)

1. **Backend-1 = Cranelift** (`wasmtime v51.0.0` family, cranelift-codegen 0.138.0 line), delivered as a **new sibling crate** `compiler/nexa-codegen-cranelift`, implementing the frozen `nexa_codegen::CodegenBackend` trait. **LLVM is not chosen now**; it remains a documented, separately-gated follow-up (design §8) requiring (a) a commissioned `apt llvm-dev` probe job observed green, or (b) explicit owner acceptance of inkwell+fork-`llvm-sys` provenance risk.
2. **Flag, never default:** `nexa build --backend=cranelift` is opt-in; default remains Backend-0 (`c11`); no config-file default is introduced; `Backend-0 stays the RC backend` (plan non-goal preserved). `--backend=llvm` is not implemented until/unless the LLVM follow-up lands.
3. **Backend-0 untouched:** `nexa-codegen-c`, `nexa-mir`, all frozen stages — zero edits; Backend-1 consumes `VerifiedMir` exactly like Backend-0.
4. **Crate count/closure:** exactly the closure in ADR-0065 (proposed); **no** crate beyond it; every crate PD-46-style pinned (tag or commit+tree digest); **`Cargo.lock` gains additive path entries only; zero `source =` lines (PD-7 intact)** — sign-off required before impl-1 (G5).
5. **Frozen allowlist: NONE.** New crate only; no frozen-stage edit of any kind (parser/sema/HIR/MIR).
6. **Unsafe: Δ0 for our crates by default** (new crate is `#![forbid(unsafe_code)]`; vendored unsafe is not capped per PD-46; the single JIT-invocation transmute site is deferred behind G4 and, if declined, **Δ0 holds** outright).
7. **Status vocabulary:** Backend-1 ships **`experimental`** in `docs/compiler/BACKENDS.md` (impl-3); Backend-0 stays the RC backend; no production-readiness claim, ever, without a separate Stage-7/13H commission.

## Alternatives considered

(A) **LLVM via system libllvm + inkwell/llvm-sys** — rejected for now: locally unavailable (§Context); CI-feasible only after an uncommissioned, unverified apt probe; pulls a binding layer + system packages into the CI contract; `llvm-sys` provenance gap (canonical repo 404; forks only); strictly more supply-chain risk for zero v0.1 gate benefit. Re-opens only via design §8.
(B) **LLVM via vendored LLVM itself** — rejected: multi-GB source build in CI; ownership of a C++ build toolchain; violates "acquisition is step 1" sizing; nothing needs it.
(C) **Self-hosted Nexa IR→machine emitter** — rejected: re-litigates register allocation, instruction encoding, relocations, trap semantics; ADR-0003 already rejected the class; no plan clause authorizes it; highest-risk possible place to write v0.1 code.
(D) **Cranelift (chosen)** — Rust-native, no system dep, MSRV-clean at v51.0.0, Apache-2.0 WITH LLVM-exception (patent grant; no copyleft; deny-allow-list addition proposed in ADR-0065), plan §5.13G "faster bring-up" clause, JIT path exists for the ASan-harness requirement.
(E) **Stay with Backend-0 only (no Backend-1)** — legitimate fallback if the owner rejects all of the above: zero cost, zero progress on the plan's §5.13G; recorded as the explicit alternative-STATUS (not a decision).

## Revisit criteria

- Owner commissions the LLVM probe job and it is observed green → this ADR is amended (not superseded) to name LLVM, or a superseding ADR is drafted (owner's call).
- `wasmtime` < v52 line ends maintenance or a security advisory lands against cranelift 0.138 → amendment; the pin moves within the 1.97.0-clean lines (v50–v52 window owned by ADR-0065).
- Differential gate fails structurally (e.g., irreducible trap-semantics mismatch) → Backend-1 halts; this ADR moves to Superseded-by-halt-note; the failure is documented, not papered over.
- Owner decrees a default switch → new PD required; **this ADR does not authorize it**.

## Consequences

- One new production crate, one new (tiny) closure, one new opt-in flag; zero behavior change for every existing invocation.
- Two new CI jobs proposed (build/differential; ASan harness if G4) — both BLOCKED-resource until first observed green (PD-47 pattern).
- The differential suite becomes the correctness story: "Backend-1 experimental; ≥ Backend-0 fixture count; zero mismatches on the CI matrix" — nothing more.

## Frozen allowlist

**NONE.**
