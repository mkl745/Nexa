# ADR-0033: Preview Sandbox Boundary and Deterministic Resource Limits

- **Status:** Accepted (Phase 10 W1 design decision; implementation lands in
  W2–W7)
- **Date:** 2026-12-20
- **Related:** `docs/tooling/PREVIEW_ARCHITECTURE.md` §5 (normative detail);
  `docs/specification/SECURITY_MODEL.md` (principles 2/4; threats T6 secret
  leakage, T7 deserialization, T8 Web viewer, T11 runtime permissions; §4
  CSPRNG/token rules); STATE_MODEL §12 (deterministic limits, loop-guard
  diagnostics); `docs/tooling/CLI.md` (exit codes); ADR-0031 (trust levels),
  ADR-0032 (shared contract); ADR-0009 (agent auto-recovery tiers — analogy
  only)
- **Resolves:** how untrusted preview input (project sources, fixtures, mock
  data) is sandboxed and resource-limited in each mode, and what the preview
  boundary explicitly does **not** protect against
- **Does not resolve:** OQ-PRV-04 (default capability grants for `native`
  harnesses); the Wasmtime/WASI plugin sandbox (SECURITY_MODEL T4,
  `nxr-plugin`, Phase 11) — a different component; OS-level process
  isolation packaging (recommended enhancement, not the normative contract)
- **Evidence:** `reports/PHASE_10_10A_DESIGN_REPORT.md`; Phase 10 W2 rule
  *"Do not execute arbitrary untrusted code without an appropriate sandbox and
  resource limits"*

## Context

Preview evaluates arbitrary project code that may be hostile or simply broken
(infinite loops, allocation bombs, deep recursion, fixture payloads crafted to
exhaust memory). The Phase 01 baseline asserted "hard isolation" and
"deterministic step/memory limits" for its MIR interpreter but did not define
the boundary, the budgets, or the failure semantics. SECURITY_MODEL's threat
matrix (T6/T7/T8/T11) and its "untrusted byte streams" principle apply to
preview inputs directly. Without a defined boundary, W2 could ship an
unbounded evaluator, and consumers could disagree on what a limit violation
looks like.

## Decision

1. **For `interpreted`/`mocked` modes, the bounded MIR interpreter *is* the
   sandbox** (PREVIEW_ARCHITECTURE §5.1): no native codegen, no FFI, no direct
   OS/filesystem/network/env access; the only outward capability surface is
   the deny-by-default mock layer (`MockNotConfigured` on any undeclared
   call); all fixture/mock inputs pass typed bounded decoding first (T7
   rules: max nesting depth 64, size caps, strict UTF-8, duplicate-key
   rejection, no polymorphic deserialization); `Secret<T>` values are always
   redacted in outputs (T6).
2. **Deterministic logical budgets, not wall-clock timers** (§5.2 table):
   MIR steps (10M default), heap (64 MiB), frames (1,000), events (10,000),
   mock calls (10,000), recursion depth (64), value/output size caps. The
   active profile is recorded in the provenance envelope and folded into the
   determinism key. On violation: evaluation stops, the output is labelled
   `incomplete: true` with `limit: {category, budget, consumed}`, a distinct
   **limit placeholder** is rendered, and the CLI exits with the
   preview-failure code (`1`). Wall-clock backstops may exist but MUST NOT
   affect output or labels (reproducibility, ADR-0032 §5).
3. **`native` mode is real execution and is NOT a sandbox against hostile
   code** — an explicit recorded non-claim. Its contract: opt-in only (never
   auto-selected for untrusted input), subprocess execution with empty network
   and project-scoped filesystem by default (capability flags per SECURITY_MODEL
   T11; exact defaults are OQ-PRV-04), no secrets in the environment, label
   `NATIVE PREVIEW — real execution, not device verification` (ADR-0031).
4. **Web viewer isolation** (W5) is unchanged from the Phase 01 baseline §5 +
   T8: `127.0.0.1` binding, CSPRNG per-session token, strict CSP, full
   escaping of all project/fixture text, no executable project content in the
   page. Viewer security tests are W7 output.
5. **Out-of-process interpreter execution** is a recommended hardening for
   untrusted projects (crash/limit isolation) but not required by the v1
   contract; the in-process bounds are normative.

## Alternatives considered

| Option | Why rejected |
|---|---|
| Wasmtime/WASI isolation for preview evaluation (T4-style) | Right long-term shape for *plugins*; heavyweight for W2's first evaluator; the frozen front end and engine crates would need a component boundary that does not exist yet. Recorded as an enhancement path, not the v1 contract |
| Wall-clock timeouts as the primary limit | Non-deterministic outputs and flakes (the nexa-http flake history is the local object lesson); STATE_MODEL §12 demands deterministic driving |
| Trusting project code in-process without limits | Violates Phase 10 W2 rule and SECURITY_MODEL principles 2/4 |
| Sandboxing `native` mode via permissions and calling it safe | Misleading; native code can do anything the OS allows outside the capability set; honest non-claim + opt-in is the accurate contract |

## Consequences

- W2's interpreter must implement step/heap/frame/event accounting from day
  one; W7 has explicit resource-limit tests (Phase 10 W7 list).
- The TCB for simulated modes is named and small (frozen front end,
  interpreter, 9B–9F crates, mock layer) and can be reviewed as a unit.
- Limit defaults are tunable but versioned through the provenance envelope —
  silently changing a default would change golden outputs and is therefore a
  documented revision of this ADR's table.
