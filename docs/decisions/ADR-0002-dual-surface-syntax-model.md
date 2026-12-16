# ADR-0002: Dual-Surface Syntax Model (Compact & Pro) Over Single Canonical IR

- **Status:** Accepted
- **Date:** 2026-12-16

## Context

`project.md` mandates two syntax surfaces — **Compact** (low-token, inference-friendly, rapid/agent authoring) and **Pro** (explicit, systems/library/large-codebase control) — while requiring that both compile to the exact same semantic model, type system, and IR without becoming two divergent languages.

The central design risk is **syntactic ambiguity, fragile whitespace, and semantic divergence**.

## Decision

1. **Both surfaces share one reserved keyword table** (aliases `mod`/`module`, `pub`/`public`, `ret`/`return` globally reserved), **identical `{ }` block delimiters**, identical operator precedence, and identical evaluation order.
2. **NO significant indentation (Python-style whitespace blocks) in Core v0.1.** Compact saves tokens via keyword brevity, local type inference, omitted semicolons (newline statement end), expression-bodied functions (`= expr`), field shorthand, and implicit tail returns — NOT fragile indentation.
3. **One hand-written recursive-descent + Pratt parser** builds a lossless green/red CST (preserving exact surface trivia/spelling for lossless formatting), then lowers to **one surface-neutral Canonical AST → HIR**.
4. **Canonical bidirectional formatter** (`nexa fmt --surface compact|pro`) converts files deterministically between surfaces.

## Validation Spike

Executed throwaway spike `poc/dual_surface_spike.py` (Python 3.11 stdlib, 2026-12-16):
- Compact and Pro samples parsed to **byte-identical canonical HIR JSON** (`PASS`).
- Bidirectional round-tripping (`Compact → Pro → HIR`, `Pro → Compact → HIR`) preserved canonical HIR (`PASS`).
- **Measured honest token savings** on that simple typed sample: 74 → 64 lexical tokens (**13.5% fewer**), 271 → 232 chars (**14.4% fewer**). (Avoids hype claims of 70–80% reduction!)

## Alternatives Considered

- **Separate parsers & separate ASTs:** Rejected — guarantees eventual semantic drift.
- **Macro/text preprocessor Compact → Pro:** Rejected — destroys accurate source spans, diagnostics, and IDE/LSP hover positions.
- **Significant indentation for Compact:** Rejected — worse syntax error recovery, harder single-line AI patches, copy-paste scope corruption risk.

## Consequences

- **Positive:** Single typechecker/MIR/backend; zero-friction mixed-mode migration; resilient brace-delimited error recovery.
- **Negative:** Globally reserving short alias keywords slightly reduces user identifier space (`mod`, `pub`, `ret` cannot be variable names). Mixed-style files need an optional `nexa check` style lint.
