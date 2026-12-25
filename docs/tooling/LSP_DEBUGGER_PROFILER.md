# Nexa LSP, Debugger, and Profiler Staged Plan (Phase 11 — Workstream 7, normative)

> **Document Status:** Normative Phase 11 W7 specification (`ADR-0045`), **implemented in Phase 11F (`11F-lsp-dbg`)** (LSP 3.17/3.18 Stage L1+L2+L3, Stage D1 debug map & `nexa debug --status`, Stage P1 build telemetry & honest `perf` probe; Stage D2 DAP and Stage P2 runtime heap/UI profilers remain explicitly deferred).
> **Decisions:** [ADR-0010](../decisions/ADR-0010-query-based-incremental-compilation.md), [ADR-0031](../decisions/ADR-0031-preview-trust-model-and-mandatory-mode-labelling.md), [ADR-0034](../decisions/ADR-0034-core-ownership-debt-before-semantic-editing.md), [ADR-0045](../decisions/ADR-0045-lsp-dap-profiler-honest-capability-staging.md).
> **Related Specs:** [AGENT_API.md](AGENT_API.md), [SEMANTIC_EDITING.md](SEMANTIC_EDITING.md), [STUDIO.md](STUDIO.md), [BUILD_SYSTEM.md](BUILD_SYSTEM.md), [PREVIEW_ARCHITECTURE.md](PREVIEW_ARCHITECTURE.md), [SECURITY_MODEL.md](../specification/SECURITY_MODEL.md), [CLI.md](CLI.md).
> **Report:** `reports/PHASE_11_11A_DESIGN_REPORT.md`.

---

## 1. Scope and non-negotiable honesty mandate

Master Prompt Phase 11 Workstream 7 requires staged delivery of LSP, debugger, and profiler capabilities with an explicit prohibition: **"Do not expose unsupported debugger capabilities as functional."**

Accordingly, this document establishes an **evidence-based capability matrix** grounded strictly in code verified in this repository on 2026-12-24, followed by staged plans (`L1`–`L3`, `D0`–`D2`, `P0`–`P2`) where every unimplemented or partially supported capability is labeled explicitly (`Implemented`, `Limited (C-line only)`, `Planned (Phase 11)`, `Deferred (Post-11)`, `Unsupported`).

**No stub command may return fake success.** Any CLI command, LSP handler, or DAP handler for an unsupported capability MUST return an explicit unsupported diagnostic / LSP `MethodNotFound` or `InvalidRequest` error / DAP `supports*: false` capability flag — never fabricated frames, fabricated profiles, or fabricated breakpoints.

---

## 2. Honest current-state capability matrix (verified against repository code, 2026-12-24)

### 2.1 LSP / Language Intelligence

| Capability | Underlying repo surface (verified) | Current status (2026-12-24) | Planned Stage |
|---|---|---|---|
| Source byte spans & line/col | `nexa-source` (`SourceMap`, `Span`, `SOURCE_SPANS.md`) | **Implemented** | Ready for L1 |
| Parse + recovery AST | `nexa-parser` (`Program::recovered`, `Error` nodes, **frozen**) | **Implemented** | Ready for L1 |
| Diagnostics JSON v1 | `nexa-diag` (`schema_version: 1`, `RepairTier`, `Fix`) | **Implemented** | Ready for L1 (`publishDiagnostics`) |
| Symbol outline & type model | `nexa-sema` (`SemanticModel`, `SymbolTable`, `TypeInterner`, **frozen**) | **Implemented** | Ready for L1 (hover, def, refs, doc symbols) |
| Canonical formatter | `nexa-format` (AST printer drops comments; `nexa-edit::format_affected_region` added in 11D) | **Implemented (trivia-preserving via `nexa-edit`)** | Wired into Stage L2 LSP `formatting`/`rangeFormatting` (`11F`) |
| LSP server (`nexa lsp`) | `compiler/nexa-lsp` + `nexa lsp` (`stdio` JSON-RPC 2.0, zero external deps) | **Implemented (Stage L1+L2)** | `11F-lsp-core` (`initialize`, sync, diagnostics, symbols, hover, def, refs, completion, sigHelp, highlight, codeAction, gated rename, inlayHint, trivia-preserving formatting; DAP `false`) |
| Studio code view | `nexa-preview::studio` (`studio.rs`) | **Read-only projection + Stage L3 Editor (LSP) panel** | `11F-studio-l3` |

### 2.2 Debugger / Debug Information

| Capability | Underlying repo surface (verified) | Current status (2026-12-24) | Honest boundary |
|---|---|---|---|
| `#line` directives in C11 output | `compiler/nexa-codegen-c/src/emit.rs:978` (`#line <n> "<file>"`) | **Implemented (C-line mapping only)** | Maps generated C lines back to `.nx` filename/line; does NOT map Nexa locals, types, ownership, or frames! |
| Host `-g` flag in Debug profile | `compiler/nexa-codegen/src/linker.rs:288` (`if options.debug_info { base_flags.push("-g") }`) | **Implemented (host C DWARF via gcc/clang)** | Produces DWARF for generated C11 internals (`nx_u_*`, C temps), NOT native Nexa DWARF debug info! |
| Host `gdb` / `lldb` stepping on Debug binary | Indirect via `#line` + `-g` | **Limited / Unverified as Nexa debugger** | Stepping may show `.nx` line numbers in generated C context; Nexa variable inspection, pretty printing, borrow/async/UI state inspection, and demangling are **NOT supported**. MUST NOT be advertised as a Nexa debugger. |
| Nexa source↔C symbol map (`nexa.debug.map/v1`) | `compiler/nexa-codegen-c/src/debug_map.rs` (`--debug-map <path>`, Debug `--emit-meta` sibling) + `nexa debug --status [--json]` | **Implemented (Stage D1, C11 line/manifest only)** | Honest `inspectable_in_host_debugger: false`; optional `gdb`/`lldb` probe (`ok: true`) in `nexa doctor` (`11F-dbg-prof`) |
| Nexa DAP server (`nexa dap`) | None in repo; `nexa debug --dap` fails `E0847` exit `1` | **Not implemented (honestly rejected with `E0847`)** | Stage D2 (Deferred / Post-11; explicitly refuses unsupported capabilities!) |
| Live native runtime inspection | `nexa-preview` provides read-only simulated `nexa.ui.state-inspector/v1` only (`OQ-UI-22`, `OQ-PRV-02` OPEN) | **Simulated preview only; live native debugger NOT implemented** | Explicitly separated from debugger! |

### 2.3 Profiler

| Capability | Underlying repo surface (verified) | Current status (2026-12-24) | Honest boundary |
|---|---|---|---|
| Compiler/runtime benchmark harness | `tools/nexa-bench/src/main.rs` | **Implemented (benchmark harness)** | Measures compile/run benchmarks; not an interactive CPU/memory profiler |
| UI performance probe | `runtime/nexa-ui/src/bin/nexa-ui-perf.rs` | **Implemented (UI benchmark probe)** | Measures UI layout/render timings on host; not a native app profiler |
| MIR optimization statistics | `nexa-codegen::ArtifactMetadata::opt_stats` (`OptStats`) | **Implemented** | Compile-time MIR pass counts only |
| Preview logical counters | `tools/nexa-preview/src/limits.rs` (`LimitCounters`: steps, heap bytes, frames, events) | **Implemented (deterministic simulated counters)** | **NOT wall-clock timing!** Per `ADR-0031` & `PREVIEW_ARCHITECTURE.md §3.2`, simulated preview modes make **no timing claims whatsoever**. |
| Build-phase timing/memory telemetry | `compiler/nexa-build/src/profiler.rs` (`nexa build --timings <path>`, `nexa profile --build [--json|--timings]`) | **Implemented (Stage P1, host-specific, excluded from cache keys)** | Emits `nexa.profile.build/v1` (`11F-dbg-prof`) |
| Native CPU / memory profiler (`nexa profile`) | `nexa profile cpu [--out <file>] [--json] -- <cmd>` (Linux `perf` + `perf_event_paranoid` probe); `heap`/`ui` rejected with `E0847` | **Implemented (Stage P1 honest probe; P2 heap/UI deferred `E0847`)** | Fails cleanly with `E0847` exit `1` without fabricated output when `perf` absent/blocked (`11F-dbg-prof`) |

---

## 3. Staged LSP 3.17/3.18 plan (`nexa lsp`)

### 3.1 Transport and security boundary (`SECURITY_MODEL.md §4`)

- **Transport (`[Decided]`, ADR-0045):** LSP 3.17/3.18 JSON-RPC 2.0 over `stdio` launched via `nexa lsp [--root <dir>]`. Standard LSP `Content-Length` framed messages on stdin/stdout; logs strictly on stderr.
- **No unauthenticated TCP:** `nexa lsp` MUST NOT bind `0.0.0.0` or any unauthenticated network socket.
- **No edits to frozen front end:** Consumes `nexa-source`, `nexa-lexer`, `nexa-parser`, `nexa-ast`, `nexa-sema`, `nexa-diag`, `nexa-build`, `nexa-edit` via public APIs.
- **Document sync:** Supports `textDocument/didOpen`, `textDocument/didChange` (incremental UTF-16 LSP ranges converted cleanly to authoritative UTF-8 byte offsets in `SourceMap`!), `textDocument/didSave`, `textDocument/didClose`. Unsaved editor buffers stay in memory only and never write to disk without explicit `workspace/applyEdit` approval.

### 3.2 Stage L1 — Read-only Core LSP (Phase 11F, unblocked by ADR-0034)

| LSP method | Capability advertised | Backing surface & guarantees |
|---|---|---|
| `initialize` / `initialized` / `shutdown` / `exit` | Server lifecycle, `positionEncoding: ["utf-8", "utf-16"]` | Reports exact `compiler_version`, supported features, and explicitly sets unsupported capabilities to `false` / `null`! |
| `textDocument/publishDiagnostics` | Diagnostic pull/push (`code`, `severity`, `range`, `relatedInformation`, `codeDescription`) | Projects `nexa-diag` `schema_version: 1` verbatim; never fabricates codes |
| `textDocument/documentSymbol` | Hierarchical `DocumentSymbol` tree | Projects frozen AST items (`fn`, `struct`, `enum`, `trait`, `impl`, `const`, `mod`, `component`, `state`) via `SourceMap` |
| `workspace/symbol` | Bounded workspace symbol search (respects result limit) | Projects `SemanticModel::symbols` across workspace |
| `textDocument/hover` | Signature + inferred/declared type + ownership mode + doc comment | Projects `SemanticModel::expr_types`, `signatures`, `components` + leading `Trivia` doc comment |
| `textDocument/definition` | Go to definition (`Location` / `LocationLink`) | Projects `SemanticModel::resolutions`, `call_resolutions`, `pattern_resolutions`, `defs`, `traits` |
| `textDocument/references` | Find references (declaration + resolved uses) | Projects `SemanticModel::resolutions`, `call_resolutions`, `pattern_bindings`, `pattern_field_bindings` |
| `textDocument/formatting` & `textDocument/rangeFormatting` | Enabled **ONLY AFTER** trivia-preserving region formatter (`SEMANTIC_EDITING.md §4.7`) lands! | Until then, `documentFormattingProvider` MUST be advertised as `false` (honesty rule: never run comment-dropping whole-file `nexa_format::format_program` on user documents!) |

### 3.3 Stage L2 — Interactive LSP Capabilities (Phase 11F, gated on 11D & ADR-0034)

| LSP method | Capability advertised | Preconditions & safety rules |
|---|---|---|
| `textDocument/completion` | Scope-aware identifier, module path, struct field, enum variant, component prop, and keyword completion | Derived from `SemanticModel::symbols` + `TypeInterner`; deterministic ordering |
| `textDocument/signatureHelp` | Active parameter & ownership mode (`borrow`/`mut`/`take`) info at call sites | Derived from `SemanticModel::signatures` |
| `textDocument/documentHighlight` | Local identifier occurrence highlights | Derived from `SemanticModel::resolutions` |
| `textDocument/codeAction` | Quick-fixes (`T1`) and advisory suggestions (`T2`) from `nexa-diag::Fix` | `T1` marked `isPreferred` with reversible edit; `T2` clearly labeled as suggestion requiring user review; `T3` NEVER offered |
| `textDocument/rename` & `textDocument/prepareRename` | Approval-gated workspace rename | Uses `SEMANTIC_EDITING.md §4.2`; refuses `extern "C"`/NIDL/`#[repr(C)]` renames and ADR-0034 Core-fenced symbols |
| `textDocument/inlayHint` | Inferred Compact local types & return types | Derived from `SemanticModel::functions.local_types` and `inferred_returns` |

> **Status (`11F-lsp-core`):** Stages L1 and L2 implemented in `compiler/nexa-lsp` and wired to `nexa lsp` (`--no-formatting` / `enableFormatting: false` verified in `tests/lsp_protocol.rs` and `compiler/nexa/tests/lsp_cli.rs`).

### 3.4 Stage L3 — Nexa Studio Integration (`STUDIO.md`)

1. Replaces `studio.rs`'s honest `"Not available — full LSP-backed editor integration is Phase 11"` placeholder once Stage L1+L2 pass headless protocol tests.
2. Preserves ALL existing `STUDIO.md` security invariants verbatim: `127.0.0.1` bind only, per-session CSPRNG token, strict CSP (no inline scripts/styles), HTML/SVG sanitization, read-only preview inspector (`OQ-UI-22`, `OQ-PRV-02` remain OPEN).
3. Studio's Recovery History panel MAY consume `.nexa/agent-tx/audit.jsonl` (`nexa.nacr.audit/v1`) from Phase 11C; if no audit log exists, it continues to render an honest empty state (never fabricates recovery entries!).

> **Status (`11F-studio-l3`):** Implemented in `tools/nexa-preview/src/studio.rs` (`nexa.studio.recovery/v1`, `nexa.studio.lsp/v1`) and wired in `compiler/nexa/src/file_mode.rs::cmd_studio` (verified by `nexa-preview` unit tests and `compiler/nexa/tests/studio_l3_cli.rs`).

---

## 4. Staged Debugger & Debug-Information Plan (honest backend boundaries)

### 4.1 Stage D0 — Honest baseline disclosure (NOW)

- `nexa build` in Debug profile emits C11 with `#line` directives (`--no-line-directives` disables) and compiles with host `-g`.
- **Honest statement:** Host `gdb`/`lldb` can display `.nx` line numbers from `#line` directives during native execution, **but** Nexa does NOT provide native Nexa debug symbols, Nexa variable/scope/type pretty printing, ownership-state inspection, async task stack decoding, or a DAP adapter. None of these are supported or advertised as functional.

### 4.2 Stage D1 — Debug Information Integration (Phase 11F, bounded & verifiable)

1. **Explicit source↔C mapping manifest (`nexa.debug.map/v1`):**
   - When building in Debug profile with `--emit-meta` or `--debug-map <path>`, `nexa-codegen-c` / `nexa-build` MAY emit a deterministic JSON map recording:
     - `source_file` + `nx_line` + `nx_span` ↔ `generated_c_file` + `c_line`
     - `nexa_symbol` + `nexa_type` ↔ `emitted_c_symbol` (clearly flagging optimized/inlined/lowered temporaries as `unavailable_in_debug_info`)
     - `backend: "c11"`, `debug_info_mode: "c11-line-directives-plus-host-g"`.
   - **Scope constraint:** Emitting `nexa.debug.map/v1` MUST NOT modify frozen `nexa-hir` or `nexa-sema`; it is derived from `VerifiedMir`, `SourceMap`, and `ArtifactMetadata::exported_symbols` already available in `nexa-codegen-c` and `nexa-build`.
2. **Optional host debugger discovery in `nexa doctor`:**
   - `nexa doctor` MAY probe optional `gdb` / `lldb` on PATH and report their presence honestly as `optional (host C-debugger only; Nexa DAP not implemented)`.
3. **Honest CLI status command:**
   - `nexa debug --status [--json]` reports exact supported capabilities (`c11_line_directives: true`, `host_debug_symbols: true`, `nexa_variable_inspection: false`, `dap_server: false`, `ui_state_debugger: false`) so editors and agents never guess!

### 4.3 Stage D2 — Minimal DAP Adapter (DEFERRED / Post-11 unless backend proves support)

A full Debug Adapter Protocol (DAP) server (`nexa dap`) is **explicitly NOT promised in Phase 11** and is gated on:

1. Verified Tier 1 `x86_64-unknown-linux-gnu` host `lldb` or `gdb` machine-interface integration (`--interpreter=dap` or MI).
2. **Mandatory honesty rules if/when Stage D2 is implemented:**
   - `InitializeResponse.capabilities` MUST explicitly advertise ONLY what works:
     - `supportsConfigurationDoneRequest: true`
     - `supportsConditionalBreakpoints: false` (unless actually verified)
     - `supportsHitConditionalBreakpoints: false`
     - `supportsFunctionBreakpoints: false`
     - `supportsStepBack: false`
     - `supportsSetVariable: false` (read-only inspection until ownership-safe mutation exists — preserves `OQ-PRV-02` and `STATE_MODEL.md §15`!)
     - `supportsEvaluateForHovers: false` (unless type-safe evaluator verified)
     - `supportsRestartRequest: false`
   - Breakpoints in optimized builds (`--release`) or lines without `#line` mapping MUST return `verified: false` with an explicit message — NEVER fake `verified: true`!
   - Any unimplemented DAP request MUST return standard DAP error response `success: false, message: "Not supported by Nexa C11 debug backend"`.
   - Native UI reactive-state debugging over DAP remains **OPEN** (`OQ-UI-22`, `OQ-PRV-02`) and is NOT claimed.

---

## 5. Staged Profiler Plan (honest capability boundaries)

### 5.1 Stage P1 — Build Telemetry & Verified Host Profiling Probe (Phase 11F)

1. **Compiler / build phase telemetry (`nexa build --timings <path.json>` / `nexa profile --build` → `nexa.profile.build/v1`):**
   - Deterministic JSON report recording per-phase wall-clock duration and peak RSS bytes (`discover_manifest_ms`, `parse_ms`, `sema_ms`, `hir_ms`, `mir_ms`, `codegen_c_ms`, `cc_link_ms`, `cache_lookup_ms`, `total_ms`, `peak_rss_bytes`, `cache_hit: bool`, `input_sha256`).
   - **Honesty rule:** Wall-clock timings are labeled host-specific measurements (never claimed deterministic across machines; excluded from build cache keys and reproducibility hashes!).
2. **External native CPU profiler wrapper (`nexa profile cpu [--out <file>] -- <cmd>`):**
   - Supported ONLY on verified Linux hosts (`x86_64-unknown-linux-gnu`) where `perf` is present and permitted by kernel `perf_event_paranoid`.
   - MUST probe host capability first (`perf --version` + non-destructive check). If `perf` is absent or blocked by kernel permissions (as in restricted containers/sandboxes!), MUST fail cleanly with an honest diagnostic (`E0847: native CPU profiling unavailable — perf not found or restricted by perf_event_paranoid`) and exit code `1` — **NEVER emit fabricated flamegraphs or mock samples!**
   - When `perf` IS available, invokes `perf record -g` + `perf script` / `perf report --stdio` and preserves raw output provenance (host CPU model, kernel version, binary SHA-256, build profile — noting that `--strip` or `-O2` reduces symbol fidelity).

### 5.2 Stage P2 — Runtime Allocation & UI Frame Profiling (Deferred / Post-11)

1. **Runtime heap profiler (`nexa profile heap`):** Deferred until `nxr-core` exposes an optional compile-time allocator-interposition hook (`profile-alloc` feature flag, zero overhead in production builds) recording allocation counts, byte totals, and live-site hashes into `nexa.profile.heap/v1`.
2. **UI frame-budget profiler (`nexa profile ui`):** Extends existing `runtime/nexa-ui/src/bin/nexa-ui-perf.rs` to emit structured `nexa.profile.ui/v1` (layout LU time, scene/display-list build time, text shaping cache hit rate, frame count) for **native host execution ONLY**.
3. **Preview boundary (`[Decided]`, ADR-0031, ADR-0045):**
   - Simulated preview modes (`interpreted`, `mocked`, `static-analysis`) MUST NEVER be reported as CPU, memory, or UI frame-rate benchmarks! Their `LimitCounters` are deterministic step/byte budgets only (`PREVIEW_ARCHITECTURE.md §3.2`).

---

## 6. Normative telemetry schemas (`nexa.debug.map/v1` & `nexa.profile.build/v1`)

### 6.1 `nexa.debug.map/v1`

```json
{
  "schema": "nexa.debug.map/v1",
  "compiler_version": "0.1.0",
  "backend": "c11",
  "debug_info_mode": "c11-line-directives-plus-host-g",
  "limitations": [
    "generated-c-variable-layout-not-native-nexa-dwarf",
    "no-dap-adapter",
    "no-ownership-state-inspection"
  ],
  "source_to_c_lines": [
    {"nx_path": "src/main.nx", "nx_line": 4, "c_line": 42}
  ],
  "symbols": [
    {"qualified_name": "app::add", "c_symbol": "nx_u_add", "nx_path": "src/main.nx", "nx_line": 2, "inspectable_in_host_debugger": false}
  ]
}
```

### 6.2 `nexa.profile.build/v1`

```json
{
  "schema": "nexa.profile.build/v1",
  "compiler_version": "0.1.0",
  "host": {"os": "linux", "arch": "x86_64"},
  "target": "x86_64-unknown-linux-gnu",
  "profile": "debug",
  "cache_hit": false,
  "phases_ms": {
    "manifest_and_graph": 1.2,
    "lex_parse": 2.4,
    "sema": 3.1,
    "hir_and_verify": 1.0,
    "mir_and_verify": 1.8,
    "codegen_c": 2.2,
    "cc_and_link": 84.5,
    "total": 96.2
  },
  "peak_rss_bytes": 18432000,
  "artifact_sha256": "sha256:<hex>"
}
```

---

## 7. OPEN questions (recorded, not resolved here)

**Preserved OPEN:** `OQ-UI-22` (state inspector transport/authorization), `OQ-PRV-02` (state-mutation triggers), `OQ-PRV-03` (hot-reload), `OQ-PRV-01` (PNG provenance).

**New OPEN questions surfaced by this design:**

| ID | Exact question | Constraints in this design | Owner / when |
|---|---|---|---|
| **OQ-LSP-01** | When should Nexa introduce a warm in-memory `nexa-query` (Salsa-style, `ADR-0010`) crate for sub-100ms LSP/Agent incremental editing, given `nexa-parser`/`nexa-sema`/`nexa-hir` are currently frozen? | Stage L1 can run stateless/in-memory full-file check on small/medium workspaces using existing public APIs without modifying frozen crates; incremental fine-grained query firewall requires either wrapping per-file boundaries in `nexa-lsp`/`nexa-agent` or a future authorized freeze-lift ADR. | Phase 11F benchmark on multi-thousand-LOC workspaces |
| **OQ-LSP-02** | Should Nexa invest in a native LLVM/Cranelift DWARF emitter (Phase 12 LLVM backend) before implementing Stage D2 DAP, rather than wrapping generated C11 `#line` directives? | Stage D2 is explicitly deferred beyond Phase 11 so Nexa never ships a misleading C-line-only DAP debugger pretending to inspect Nexa variables. | Phase 12 backend architecture review |

---

## 8. Acceptance criteria for Phase 11F implementation

1. **Headless LSP protocol suite:** Automated headless JSON-RPC LSP client tests verify `initialize`, `didOpen`/`didChange`, `publishDiagnostics`, `documentSymbol`, `hover`, `definition`, `references`, `completion`, and rejection of unsupported methods.
2. **Honest capability flags:** Negative tests prove `nexa debug --status` accurately reports `dap_server: false`, `nexa lsp` sets `documentFormattingProvider: false` until comment-preserving formatting lands, and `nexa profile cpu` exits `1` with an explicit diagnostic when `perf` is unavailable (zero fake output).
3. **Security boundary:** `nexa lsp` communicates strictly over `stdio`; no TCP socket is bound; Studio retains `127.0.0.1` + per-session token + strict CSP.
