# ADR-0067: Backend-1 optimization scope — CLIF `opt_level=none` first; MIR O0/O1/O2 unchanged upstream; no performance claims until Stage 7 (Phase 13G, Proposed)

- **Status:** **Accepted — 13G-impl-1 scope only** (2026-12-31, owner pre-approval commission; PD-49). impl-1 runs CLIF `opt_level=none`; MIR pipeline untouched; `opt_level=speed` NOT commissioned; no performance claim of any kind. (Previously: Proposed, 2026-12-31 design session.)
- **Date:** 2026-12-31 (UTC)
- **Related:** ADR-0064/0065/0066; `nexa-mir::optimize_mir` (O0/O1/O2 + re-verification); ADR-0018 (performance measurement method, Stage-7 method for claims); plan §5.13G (exit gates, §13H boundary); PHASE_13_PLAN §5.13H
- **Resolves (proposed):** what optimization Backend-1 applies, at which slice, and what may never be claimed before 13H
- **Does not resolve:** 13H commission; any benchmark; egraph tuning; PGO

## Context

- Plan exit gates (§5.13G) demand **correctness parity**, not speed: "Differential suite ≥ Backend-0 fixture count; zero differential mismatches; JIT path ASan-clean; both baselines; … no LLVM/performance-superiority claim without Stage-7 method."
- Nexa already owns an optimization story *above* codegen: `nexa-mir::optimize_mir` runs O0/O1/O2 with re-verification between passes. Backend-1 must consume the same optimized MIR — duplicating or forking that pipeline is forbidden drift.
- Cranelift's own `opt_level` is a *separate* knob (CLIF-level legalization + egraph opts), independent of MIR opts. Mixing two optimization axes without a contract breaks differential diagnosis.

## Decision (Proposed)

1. **Slice order.** impl-1..2 (differential bring-up and corpus expansion) run with **CLIF `opt_level=none`**, matching Backend-0's -O0 emission shape; the differential matrix in impl-2 is `{backend} × {MIR O0, MIR O2}` — MIR optimization parity is measured *through* Backend-1 as a differential dimension, not separately claimed.
2. **MIR pipeline untouched.** `nexa-mir::optimize_mir` is consumed as-is; Backend-1 adds **no** MIR passes, no E-graph glue, no pass reordering, no additional fuel/limits. E0910..E0915 re-verification runs exactly as on the Backend-0 path.
3. **`opt_level=speed` CLIF tier is a later, owner-gated slice (impl-3+, optional).** It may only land behind the same differential corpus with **zero mismatches** required; "it passed the hello-world suite" is not sufficient. If any opt-level diverges, impl halts per ADR-0064 §Revisit — opt levels are reduced, never the gates.
4. **Never in 13G:** Cranelift egraph pipeline as a *default*; cross-crate inlining/LTO analogues; PGO/BOLT; autovectorization or SIMD claims; compile-time or code-size claims. All are performance artifacts ⇒ Stage-7 method (13H), which is **deferred** and remains separately commissioned.
5. **Claims vocabulary (binding).** After impl-4, the only permitted sentences are of the form: "Backend-1 reproduces the Backend-0 differential corpus {N}/{N} fixtures with zero mismatches on {CI matrix}." Any other performance sentence (including "Cranelift compiles faster", "Cranelift output is smaller/faster than C11", and any cross-language number) is prohibited until Stage-7 method evidence exists (13H).
6. **13H boundary recorded:** 13H (benchmark vs Flutter/Kotlin, Stage-7 method, plan §5.13H) is uncommissioned and out of scope here; 13G produces no numbers for it. 13E (iOS, PD-9) untouched. 13C impl-3/4 (PD-31) untouched. No PD-19/PD-17 interaction.

## Alternatives considered

(A) **`opt_level=speed` from day 1** — rejected: confounds codegen bugs with optimizer bugs; differential failures become un-diagnosable; and "faster" is unclaimable anyway until 13H.
(B) **Forking MIR passes per backend** — rejected: two MIR semantics = no differential possible; violates the frozen-pipeline design.
(C) **"Backend-1 with no MIR opts and no CLIF opts, documented as O0-only"** — legitimate minimal reading; **not** chosen as the only tier (it forecloses the impl-3 opt tier), but impl-1/2 are exactly this shape; the full thing is the sequence above.
(D) **Skip the O2 differential dimension** — rejected: O2 re-verification artifacts are the historically risky part of the pipeline; the O2 column is cheap insurance and catches cross-pass drift a backend-specific bug can mask.

## Revisit criteria

- 13H commissioned → the opt-tier ladder and any claims wording are revisited there, with Stage-7 method evidence.
- impl-2 O2 column shows mismatches → Diagnose first; if root cause is MIR O2 itself, the bug is filed against `nexa-mir` (fix via normal freeze-governed process, e.g. ADR-0030-class narrow exception), **not** normalized in Backend-1.
- Cranelift 0.139+ lands (floor-raise) → opt-tier behavior re-measured; this ADR amended.

## Frozen allowlist

**NONE.**

## Unsafe delta

**Δ0** (no code; no unsafe; `nexa-mir` untouched).
