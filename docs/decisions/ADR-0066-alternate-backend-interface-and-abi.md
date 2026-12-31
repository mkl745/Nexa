# ADR-0066: Backend-1 interface — CLIF lowering of `VerifiedMir`, unchanged runtime C ABI, shared symbol mangling, honest debug-map boundary (Phase 13G, Proposed)

- **Status:** **Accepted — 13G-impl-1 scope only** (2026-12-31, owner pre-approval commission; PD-49). G3: trap mapping = explicit abort-symbol calls (design-recommended). G4: differential execution = `cranelift-object` + system `cc` + subprocess (AOT+subprocess, Δ0); in-process JIT transmute NOT commissioned (impl-3 owner-gated). G8: differential harness location = `compiler/nexa-codegen-cranelift/tests/`. G9: NO additive telemetry field — `CodegenOutput` unchanged; harness times externally. (Previously: Proposed, 2026-12-31 design session.)
- **Date:** 2026-12-31 (UTC)
- **Related:** ADR-0064/0065/0067; `compiler/nexa-codegen/src/lib.rs` (`CodegenBackend`, `CODEGEN_ABI_VERSION = 1`); `compiler/nexa-codegen-c/src/{emit.rs,debug_map.rs}`; `runtime/nxr-core/nxr_core.h`; `docs/compiler/CODEGEN.md`; ADR-0003; ADR-0045 (Stage-D1 honesty rule)
- **Resolves (proposed):** how MIR becomes Cranelift IR and where Backend-1 plugs into the existing contract
- **Does not resolve:** acceptance; perf; DWARF details (debug slice, §6); the G4 transmute policy (§7)

## Context

- `nexa_codegen::CodegenBackend` is the frozen plug-in contract ("Tier 1 Cranelift, Tier 2 LLVM plug into this exact trait without altering `nexa-hir`, `nexa-mir`, or the CLI" — trait doc on the trait). `CODEGEN_ABI_VERSION = 1`. It is consumed, not altered, by Backend-1.
- `VerifiedMir` is the only sanctioned codegen input; by the type level, unverified MIR cannot reach the backend. The MIR verifier (E0910..E0915) is upstream and unchanged.
- Backend-0's runtime ABI is the `nxr_*` C ABI plus a C11 runtime preamble it emits inline; the system linker links both. Backend-1 must call the identical `nxr_*` symbols — one runtime, two producers.
- Overflow/trap semantics are the only genuinely behavioral divergence risk identified (design §5.4); handled here (§5).

## Decision (Proposed)

1. **Lowering: MIR → CLIF, 1:1 CFG.** Each MIR block maps to a CLIF block; MIR locals map to CLIF `Variable`s (impl-1: allocas + loads/stores at `opt_level=none`; no mem2reg in impl-1). MIR terminators map directly (`Goto/Branch` → CLIF `brif/jump`; `Return` → `return`; `Unreachable` → `trap`). Aggregates/enums use the same explicit layouts MIR already fixes (explicit discriminants; same size/alignment rule the C11 emitter documents — generated code stores the payload then discriminant, in one fixed order, matching the C layout Backend-0 emits).
2. **Direct calls** to same-module functions → CLIF `call fn[callee]`. **Runtime calls** (`nxr_*`) → `Linkage::Import` declarations with the exact C signatures from `nxr_core.h` (int/ptr/i64 sret rules per `docs/compiler/CODEGEN.md`); no Rust ABI crosses the boundary anywhere.
3. **Symbol mangling:** reuse Backend-0's `nx_u_…` scheme verbatim, including the debug-correlation suffix rules (`debug_map`-facing names identical). A debugger sees the same symbol universe under both backends.
4. **Crate boundary:** new `compiler/nexa-codegen-cranelift` (`#![forbid(unsafe_code)]`); depends only on `nexa-codegen` (trait + `TargetSpec`), `nexa-mir`, `nexa-diag`, `nexa-source` + the ADR-0065 closure. **Zero** edits to `nexa-codegen`, `nexa-codegen-c`, `nexa-mir`, or any frozen crate. `nexa-codegen`'s trait doc mention stays accurate as-is.
5. **Overflow/trap mapping (the behavioral crux).** MIR overflow ops are lowered to explicit checks that call **the same runtime abort symbol Backend-0 uses** (`nxr__abort_overflow`-family per CODEGEN.md — exact symbol name lifted from the Backend-0 source at impl-1), never to a bare Cranelift `trap`. Exit observables (`exit code`, stdout) therefore match by construction. Trap-vs-abort payload bytes are explicitly **not** compared by the differential runner. (Alternative: bare `trap` + exit-code normalization in the runner — **rejected** for impl-1/2 because it masks real divergence classes; may be revisited with G3.)
6. **Debug map (`nexa.debug.map/v1`).** impl-1..3: `CodegenOutput.debug_map_json = None`; `--debug-map` with `--backend=cranelift` fails with the Stage-D1-style honest error (exit 1, diagnostic, per ADR-0045). Debug slice (separate owner commission): DWARF via `gimli` (already in the ADR-0065 closure), `generated_by: "cranelift"` added as an **additive field** to the map (format stays `nexa.debug.map/v1`; `inspectable_in_host_debugger: false` unchanged); host `gdb`/`lldb` probe unchanged; no DAP.
7. **CodegenOutput telemetry.** Reuse `CodegenOutput` unchanged; `emitted_c: None`. Backend-1 sets `cc_link_ms` = AOT link time (subprocess) and leaves `codegen_c_ms = 0.0`?? — **Rejected** (semantic drift). Instead: impl-1 records timings in the differential harness; the proposed additive `codegen_native_ms: Option<f64>` field is owner decision G9 (ABI-neutral, API-additive). Default if declined: no timing fields set, harness measures externally.
8. **JIT invocation boundary (the one unsafe candidate).** `cranelift_jit::JITModule::finalize_definitions()` yields raw pointers; calling them requires a transmute to `extern "C" fn`. **This ADR proposes: impl-1/2 differential execution uses cranelift-object + system `cc` + subprocess** (zero unsafe, same evidence quality for observables). The in-process JIT runner (needed only if the owner wants the residency/latency leg) is **impl-3, owner-gated (G4)**, and if commissioned adds exactly **one** enumerated unsafe site in the harness crate — never in `nexa-codegen-cranelift` — dispositioned per the cap-ratification pattern (PD-40/44; Δ 106/39 → 107/40). This ADR does not itself extend the cap.
9. **Target support for impl-1..4:** `x86_64-unknown-linux-gnu` only; `aarch64-unknown-linux-gnu` designed-in (table in design §5.3), not commissioned; every other `known_targets()` row fails closed with an explicit "target not supported by Backend-1 (impl-1 scope)" diagnostic — never a silent wrong-arch artifact.
10. **Feature gates:** no new cargo feature in `nexa-codegen-cranelift` is required to *build* it (the crate is simply never defaulted into the CLI invocation path); the CLI flag is the only gate. (Feature-gating the crate in `nexa`'s Cargo.toml is allowed and proposed as `backend-cranelift` — additive, off by default — decision G8's sibling; listed, not imposed.)

## Alternatives considered

(A) **Lower MIR → LLVM IR text, shell out to `clang`** — rejected with ADR-0064 (LLVM unavailable locally).
(B) **Reuse Backend-0's C output as Cranelift input** — nonsense architecture (defeats Backend-1 entirely); rejected.
(C) **Bare Cranelift traps + normalized exit codes** — rejected in §5 (masks divergence); retained as documented G3 alternative.
(D) **In-process JIT differential from day 1** — rejected as the *default* (G4); keeps Δ0 achievable for impl-1/2; AOT+subprocess is weaker on residency latency, stronger on isolation; observables identical.
(E) **New debug-map format version for Backend-1** — rejected; Stage-D1's rule is one format, honest capability flags; additive field only.

## Revisit criteria

- Divergence found in trap/abort mapping during impl-2 → G3 reopened; if unresolvable, Backend-1 halts (ADR-0064 §Revisit).
- A commission needs Windows artifacts → new ADR; `windows-sys` sections stay dropped from the vendored region/jit manifests until then.
- Debug slice commissioned → this ADR amended to name the DWARF producer and the additive map field's exact schema.

## Frozen allowlist

**NONE.**

## Unsafe delta

**Δ0** proposed default (AOT+subprocess differential; forbid on the production crate; harness-only transmute deferred to G4).
