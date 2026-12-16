# Phase 1 Feasibility Spikes (`poc/`)

> **Status: Throwaway research artifacts — NOT production compiler implementation.**

Files in this directory exist solely to empirically test high-risk architectural assumptions during **Phase 01 (Research, Feasibility, Product Definition, and Master Architecture)** before committing to Phase 2–3 implementation.

| File | ADR Validated | Purpose | Dependencies | Status |
|---|---|---|---|---|
| `dual_surface_spike.py` | [ADR-0002](../docs/decisions/ADR-0002-dual-surface-syntax-model.md) | Tests whether Compact and Pro syntax subsets parse into byte-identical canonical HIR JSON and round-trip cleanly via bidirectional formatting | Python 3.11 stdlib only | Verified (`PASS`, 2026-12-16) |
| `exp_2b_ownership_model.py` | [ADR-0004 v2](../docs/decisions/ADR-0004-memory-and-ownership-model.md) | Executable abstract ownership checker for **OQ-2 / Experiment 2B** (10 hard patterns / 22 sub-cases across iterators, slices, closures, cycles, async `.await`); exposes 5 v1 gaps and verifies v2 | Python 3.11 stdlib only | Verified (`PASS` 22/22, 2026-12-16) |

Run:

```bash
python3 poc/dual_surface_spike.py
python3 poc/exp_2b_ownership_model.py
```

These files are not part of the planned Nexa compiler codebase and will be retired or moved to reference archives once Phase 2 (Formal Language Specification) and Phase 3 (Compiler Frontend) begin.
