# Phase 11 Sub-Milestone Implementation Plan (11A–11H, normative)

> **Document Status:** Phase 11A design-only (2026-12-24). Normative dependency-ordered execution plan for **Phase 11 — Agent Intelligence, Auto-Recovery, Packages, and Ecosystem**.
> **Report:** `reports/PHASE_11_11A_DESIGN_REPORT.md`.
> **Related ADRs:** [ADR-0009](../decisions/ADR-0009-agent-safety-and-auto-recovery.md), [ADR-0010](../decisions/ADR-0010-query-based-incremental-compilation.md), [ADR-0015](../decisions/ADR-0015-package-resolver-and-mirror-format.md), [ADR-0031](../decisions/ADR-0031-preview-trust-model-and-mandatory-mode-labelling.md), [ADR-0034](../decisions/ADR-0034-core-ownership-debt-before-semantic-editing.md), [ADR-0041](../decisions/ADR-0041-agent-api-protocol-and-context-budgets.md)–[ADR-0046](../decisions/ADR-0046-plugin-sandboxing-capabilities-and-revocation.md).

---

## 1. Architectural gates governing all Phase 11 sub-milestones

Every Phase 11 sub-milestone MUST obey five non-negotiable repository constraints:

1. **ADR-0034 Core ownership sequencing gate (`[Decided]`):**
   - **Unblocked now:** All read-only Phase 11 workstreams (Agent read queries, context-efficient slices, diagnostics, outlines, compatibility read checks, package/lockfile inspection, registry protocol design, LSP Stage L1 read-only core, debug-status/profiler-build telemetry).
   - **Gated:** Semantic editing & agent write operations (`11D`) MUST enforce `ADR-0009` T0–T3 policy and `ADR-0034` Core ownership boundaries (fail closed `AGT_CORE_WRITE_GATED` on retained `E0920`, `E0601`, `E0603`, non-Copy `State`, partial-move, or `unsafe`/FFI shapes). No write path may weaken a Core safety fence.
2. **Frozen front-end boundary:** `compiler/nexa-parser`, `compiler/nexa-sema`, and `compiler/nexa-hir` remain **frozen** throughout Phase 11 unless a separate, explicit freeze-lift ADR is approved.
3. **Preserved Phase 10 / 10.5 limitations:** Existing limitations in `docs/release/KNOWN_LIMITATIONS.md` (transitions/nav/anim in preview, `TextField` semantics sync, pending Nexa-level future, `Handler::new_async`, `E0913`, E0920 gates, provisional `ui::run`, no native pixel renderer, SVG-only screenshot `OQ-PRV-01`, read-only Studio prototype) remain explicitly preserved and unresolved.
4. **Preserved OPEN OQs:** No sub-milestone in Phase 11 may silently close `OQ-UI-22`, `OQ-UI-23`, `OQ-UI-21`, `OQ-UI-16`, `OQ-PRV-01..04`, `OQ-LAY-*`, `OQ-RND-*`, `OQ-A11Y-05`, `OQ-TXT-*`, `OQ-GFX-02/03`.
5. **Honesty & security invariants (Contract §1–§15):**
   - No public registry service is created, deployed, or authorized.
   - No unsupported debugger or profiler capability is advertised as functional.
   - Default `nexa build` remains `--repair=off`; partial builds NEVER release or poison production CAS.
   - External crates (PubGrub, Wasmtime, cryptographic verifiers) remain optional and pass license + offline dual-toolchain (`1.97.0` & `1.100.1`) review before entering `Cargo.toml` / `vendor/`.

---

## 2. Dependency-ordered sub-milestone graph (11A → 11H)

```text
  [ADR-0034 Read-Only Unblocked]              [Independent Ecosystem Track]
                 │                                          │
                 ▼                                          ▼
         ┌──────────────┐                           ┌──────────────┐
         │ 11A-design   │ (THIS SESSION — docs/ADRs)│   11E-pkg    │ (W5 Pkg Mgr + W8 Compat/Migrate)
         └──────┬───────┘                           └──────┬───────┘
                ▼                                          │ (parallelizable!)
         ┌──────────────┐                                  │
         │ 11B-agent-ro │ (W1+W2 Read-only Agent API)      │
         └──────┬───────┘                                  │
                ▼                                          │
         ┌──────────────┐                                  │
         │ 11C-nacr     │ (W4 Stages A/C/D/E + B advisory) │
         └──────┬───────┘                                  │
                ▼                                          │
         ┌──────────────┐                                  │
         │ 11D-edit     │ (W3 Semantic Editing + gated    │
         │              │  Agent writes; ADR-0034 gated)  │
         └──────┬───────┘                                  │
                ▼                                          ▼
         ┌──────────────┐                           ┌──────────────┐
         │ 11F-lsp-dbg  │ (W7 LSP L1/L2/L3 + D1/P1)  │ 11G-plugin   │ (W9 Plugin Sandbox + W6 local
         └──────┬───────┘                           │              │  registry protocol tests)
                └───────────────────┬───────────────┘──────┬───────┘
                                    ▼                      │
                             ┌──────────────┐              │
                             │ 11H-closure  │◄─────────────┘
                             │ (Integration,│
                             │ 11 ACs, Rpt) │
                             └──────────────┘
```

---

## 3. Detailed sub-milestone specifications and handoffs

| Sub-milestone | Workstreams covered | Scope (bounded) | Dependencies & ADR-0034 status | New / updated modules (Contract §28) | Required exit gate / handoff artifacts |
|---|---|---|---|---|---|
| **11A-design** *(complete in this session)* | W1–W9 design | Normative contracts, schemas, ADRs (`ADR-0041`–`ADR-0046`), sub-milestone plan, design report | Baseline 1.97.0 (1,067/0/0) & 1.100.1 (1,135/0/0) verified | `docs/tooling/AGENT_API.md`, `SEMANTIC_EDITING.md`, `PACKAGE_MANAGER.md`, `REGISTRY_SECURITY.md`, `LSP_DEBUGGER_PROFILER.md`, `PLUGIN_SECURITY.md`, `docs/compiler/RECOVERY_ENGINE.md`, `docs/specification/COMPATIBILITY_STRATEGY.md`, `docs/architecture/PHASE_11_PLAN.md`, `ADR-0041..0046`, `reports/PHASE_11_11A_DESIGN_REPORT.md` | All 9 workstreams normatively specified; zero implementation started; frozen crates untouched; report committed |
| **11B-agent-ro** | W1 (read-only) + W2 (context-efficient) | Stdio JSON-RPC 2.0 server (`nexa agent serve`) implementing read-only v1 queries (`project/discover`, `project/symbols`, `symbol/summary`, `symbol/inspect`, `type/inspect`, `deps/graph`, `deps/slice`, `diag/check`, `diag/summary`, `source/range`, `symbols/changed`, `compat/check`) with strict `max_bytes`/`max_items` budgets, secret redaction, and `read_only` default | Depends on 11A. **UNBLOCKED by ADR-0034** (read-only; zero edits to frozen parser/sema/HIR). Respects `OQ-UI-22`/`OQ-PRV-02` OPEN. | New crate `compiler/nexa-agent` + `nexa agent serve` wiring in `compiler/nexa` | Schema validation tests, truncation/budget golden tests, path-escape & secret-redaction negative tests, full 1.97.0 & 1.100.1 suites green → hands stable v1 read schemas to 11D & 11F |
| **11C-nacr** | W4 (Stages A, B advisory, C, D, E) | Safe NACR subset: Stage A deterministic T1 syntax repairs (`--repair=syntax`, default `--repair=off`), Stage B advisory T2 suggestions (never auto-applied, T3 hard-blocked), Stage C module/package failure isolation (`--keep-going`), Stage D 4-state contract (`COMPLETE`/`DEGRADED`/`PREVIEW_ONLY`/`FAILED` + `preview --allow-partial` + CAS isolation), Stage E `.nexa/agent-tx/` snapshots, `nexa.nacr.audit/v1`, and SHA-256 pre-image-verified `nexa repair rollback` | Depends on 11A (can also run after/beside 11B). **UNBLOCKED by ADR-0034** for T0/T1 syntax recovery & build-state isolation without touching frozen parser/sema/HIR (`OQ-REC-02` noted). | New crate `compiler/nexa-recovery`; isolated updates to `compiler/nexa-build` (Stage C/D) and `compiler/nexa` CLI (`--repair`, `--allow-partial`, `nexa repair`) | 100% byte-exact rollback tests; T2-approval & T3-block negative tests; partial-build-never-releases & CAS-isolation negative tests; audit JSONL schema tests → hands `.nexa/agent-tx/` & `BuildState` to 11D & 11F |
| **11D-edit** | W3 (Semantic editing) + W1 (write methods) | Trivia-preserving localized editing (`add_declaration`, `remove_declaration`, `update_import`, `format_affected_region`, `rename_symbol`, `change_type`, `extract_function`, `apply_structured_patch`) wired to Agent API `edit/refactor`, `patch/preview`, `patch/apply`, `patch/rollback` | Depends on **11B + 11C**. **Gated by ADR-0034:** 11D-A (unblocked: T1 localized/import/format edits + T2 preview/diff planning); 11D-B (ADR-0034-gated: applying T2 semantic edits requiring explicit approval & fail-closed Core ownership gate `AGT_CORE_WRITE_GATED`). | New crate `compiler/nexa-edit`; write handlers in `compiler/nexa-agent` | 100% comment-preservation tests (`//`, `///`, nested `/* */`); minimal-diff & UTF-8 boundary tests; Compact/Pro parity tests; ADR-0034 gate refusal tests; byte-exact rollback tests → hands trivia-preserving formatter & rename engine to 11F |
| **11E-pkg** *(independent track)* | W5 (Package manager) + W8 (Compatibility & migration) | PubGrub CDCL resolution (after `OQ-PKG-01` MPL-2.0 license review!), `nexa-index/v1` local `file://` mirror fetch (zero code execution, tar-slip/bomb defenses), `nexa.lock` v2, `--offline`/`--locked`/`--frozen`, `[patch]` local dev, `[target.'cfg(...)'.dependencies]`, SPDX license & security audit (`nexa audit`), package/adapter/language compat checks (`nexa compat check`), deterministic reversible T1 migration (`nexa migrate`) | Depends on 11A (independent of 11B–11D; runs in parallel!). **UNBLOCKED by ADR-0034.** No public registry service created or operated! | New crate `compiler/nexa-pkg`; extensions to `nexa-build` manifest/lockfile/codes, `nexa-adapter`, `nexa` CLI | License review record for PubGrub (`OQ-PKG-01`); PubGrub derivation-tree conflict tests; `file://` air-gapped mirror round-trip & `nexa vendor` tests; checksum tamper & tar-slip negative tests; lockfile v1 backward compat; deterministic reversible migration tests |
| **11F-lsp-dbg** | W7 (LSP, debugger, profiler) + Studio L3 | Stdio LSP 3.17/3.18 server (`nexa lsp`: Stage L1 diagnostics/symbols/hover/def/refs, Stage L2 completion/signatureHelp/codeAction/approval-gated rename/trivia-preserving formatting), Studio Recovery History & Editor (LSP) wiring (preserving localhost token/CSP & `OQ-UI-22`/`OQ-PRV-02` OPEN), honest Stage D1 `nexa.debug.map/v1` + `nexa debug --status` (NO fake DAP), Stage P1 `nexa build --timings` / `nexa profile --build` + honest `perf` probe (`E0847` when unavailable) | Depends on **11B + 11D**. Read-only LSP L1 unblocked by ADR-0034; L2 rename respects ADR-0034 gates. | New crate `compiler/nexa-lsp`; honest updates to `nexa-preview::studio`, `nexa-codegen-c` debug map, `nexa` CLI (`lsp`, `debug`, `profile`, `--timings`) | Headless LSP JSON-RPC protocol test client suite; Studio CSP/token regression suite; negative tests proving unsupported DAP/profiler return explicit errors (zero fake output) |
| **11G-plugin** | W9 (Plugin security) + W6 (local registry protocol conformance) | Optional `compiler/nexa-plugin` crate (Wasmtime/WASI 0.3 behind opt-in feature per Contract §6 & `OQ-PLG-01`), deny-by-default capability broker, memory/fuel/epoch/host-call limits, trust/digest pinning, `nexa.plugin.audit/v1`, `nexa.plugin.revocation/v1`, `nexa audit --plugins`, plus local loopback/`file://` registry protocol conformance tests (`nexa-index/v1` rollback/sig/yank/advisory rejection — strictly local test harness, NOT a public service!) | Depends on **11E** (integrity/signatures/lockfile) and **11C/11D** (patch proposals & audit). | New optional crate `compiler/nexa-plugin`; `nexa audit` integration; local mock registry test harness in `nexa-pkg` | Sandbox escape & capability-denial negative tests; infinite-loop/OOM/timeout containment tests; revocation blocking & teardown tests; local registry protocol negative tests |
| **11H-closure** | All W1–W9 integration & acceptance gate | End-to-end Phase 11 verification against all 7 Phase 11 acceptance criteria on Rust 1.97.0 & 1.100.1 (incl. doctests), clippy `-D warnings`, scoped `cargo fmt`, updated `KNOWN_LIMITATIONS.md`, and `reports/PHASE_11_REPORT.md` (21-section format) | Depends on **11B, 11C, 11D, 11E, 11F, 11G** (with any incomplete/gated sub-feature honestly reported per Contract §2 & §15) | `docs/release/KNOWN_LIMITATIONS.md`, `reports/PHASE_11_REPORT.md` | All 7 Phase 11 acceptance criteria verified with reproducible evidence (or documented limitations / blockers); clean handoff to Phase 12 |

---

## 4. Explicit inter-milestone handoff invariants

1. **11A → 11B/11C/11E:** Every implementing agent MUST read `reports/PHASE_11_11A_DESIGN_REPORT.md`, the relevant normative design document, and `ADR-0041`..`ADR-0046` before writing code.
2. **11B → 11D & 11F:** `nexa-agent` v1 read schemas (`SpanDto`, `SymbolSummary`, `CoreGateFlags`) become the shared DTO vocabulary consumed by `nexa-edit` and `nexa-lsp`.
3. **11C → 11D & 11F:** `.nexa/agent-tx/` snapshot/rollback protocol (`nexa.nacr.audit/v1`) and `BuildState` (`COMPLETE`/`DEGRADED`/`PREVIEW_ONLY`/`FAILED`) are the mandatory foundation for all mutating operations in 11D and Studio recovery history in 11F.
4. **11E → 11G:** `nexa.lock` v2 SHA-256 digests and signature verification primitives are reused verbatim by `nexa-plugin` trust pinning and revocation verification (zero duplicated crypto!).
5. **Phase 11 → Phase 12:** Hardening, fuzzing, independent security audit, LLVM/DWARF backend evaluation (`OQ-LSP-02`), and release readiness belong strictly to Phase 12 — never pulled prematurely into Phase 11.
