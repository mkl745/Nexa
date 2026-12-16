# Auto-Recovery, Agent API & Nexa Studio Architecture

> **Document Status:** Phase 01 Baseline (2026-12-16)  
> **Covers:** Workstream 12 (Auto-Recovery & Agent Architecture) & Workstream 13 (Nexa Studio & Ecosystem).  
> **Related ADR:** [ADR-0009](../decisions/ADR-0009-agent-safety-and-auto-recovery.md).

---

## PART A — Auto-Recovery & Agent Architecture (Workstream 12)

### 1. Core Safety Principle

> **A repair that merely makes code compile is NOT necessarily behavior-preserving.**  
> Nexa strictly separates **syntax isolation / mechanical fixes** from **semantic / behavior-altering changes**. Auto-recovery MUST NEVER silently change runtime logic, swallow errors, weaken security checks, or fabricate business logic to turn a red build green.

### 2. Four-Tier Repair Classification Policy

| Tier | Category | Examples | Confidence Requirement | Auto-Apply Allowed? | Behavior-Preserving? |
|---|---|---|---|---|---|
| **T0 — Lossless Isolation** | In-memory parser error recovery for partial build/preview ONLY | Inserting virtual `;` or `}` token, wrapping junk tokens in CST `Error` node | Structural only (never writes disk!) | **In-memory only** (never modifies source file!) | N/A (flags `preview_only: true`, blocks prod build) |
| **T1 — Mechanical Deterministic** | Provably semantics-preserving edits from exact compiler facts | Remove unused import, add missing explicit type annotation from already-inferred `Ty`, normalize `pub`/`public` style, insert missing `,` | **≥ 0.95** (exact AST proof) | **Opt-in only** (`nexa fix --tier=1`) or editor quick-fix | **Yes** (verified by post-patch HIR equivalence test where applicable!) |
| **T2 — Heuristic Semantic Suggestions** | Likely intent, **requires review** (may affect perf, API, or edge cases) | Add `.clone()` to satisfy move error (allocates!), stub missing `match` arm with `todo!()`, scaffold missing `trait` impl signature, fix typo via edit distance | **0.50–0.94** | **NEVER auto-applied** — emitted as candidate patch for human/agent choice | **No / Conditional** |
| **T3 — Behavior-Altering (Blocked)** | Changes control flow, types, security, or error semantics | Wrapping failing code in empty catch/`unwrap_or_default`, altering function return type, deleting failing assertions/tests, removing `unsafe`/permission checks, stubbing real logic with mocks | N/A | **HARD BLOCKED** from `nexa fix` / `auto_apply` policy engine! | **NO** |

### 3. Failure Isolation, Partial Build & Preview-Only State
- **CST/AST `Error` Nodes:** Syntax failures stay local to the broken declaration/statement; sibling items continue through resolution, typechecking, LSP hover, and Preview rendering.
- **Poison Types (`Ty::Error`):** Prevent cascading fake errors (one typo on `let x` won't spawn 40 spurious type mismatches).
- **Partial Build State:** Explicitly tracked as `BuildState = Clean | PartialPreview | Failed`. A `PartialPreview` state allows `nexa preview` to render working UI components with red dashed placeholders for broken nodes, while **refusing to emit a production binary**!

### 4. Structured Diagnostic Schema (`schema_version: 1`)

```json
{
  "schema_version": 1,
  "code": "E0402",
  "severity": "error",
  "stage": "borrow",
  "message": "use of moved value `name`",
  "primary_span": { "file": "src/main.nx", "start_byte": 142, "end_byte": 146, "line": 8, "col": 12 },
  "secondary_labels": [
    { "message": "value moved here into `consume`", "span": { "file": "src/main.nx", "start_byte": 110, "end_byte": 114, "line": 7, "col": 13 } }
  ],
  "notes": ["`String` does not implement `Copy`"],
  "fixes": [
    {
      "id": "fix_borrow_instead",
      "repair_tier": "T2",
      "confidence": 0.72,
      "behavior_impact": "changes_callee_signature_if_owned_not_required",
      "auto_apply_allowed": false,
      "summary": "Borrow `name` instead of moving it",
      "symbol_edit": { "kind": "replace_span", "span": { "start_byte": 110, "end_byte": 114 }, "new_text": "name" }
    }
  ]
}
```

### 5. Reversible Patch Transactions & Audit Trail
Every edit executed through `nexa-agent` goes through an atomic transaction log (`.nexa/agent-tx/audit.jsonl`, ignored by Git by default or opt-in committed):
1. Verify **`pre_image_sha256`** matches every target file on disk (rejects stale/concurrent edits cleanly!).
2. Dry-run **parse + check** in an in-memory Salsa overlay snapshot *before* writing disk; report delta of diagnostics (`fixed_errors`, `introduced_errors`).
3. Reject if policy disallows `repair_tier` or `auto_apply_allowed == false`.
4. Write atomically via temp file + rename.
5. Emit **transaction record**: `{ tx_id, timestamp, actor, rationale, files_touched, pre_sha256, post_sha256, forward_patch, inverse_patch, tier, diagnostic_delta }`.
6. `nexa agent rollback <tx_id>` restores exact pre-image bytes (verified against `pre_sha256`).

### 6. Agent API & Context-Efficient Project Inspection (`nexa agent`)
Transport: **JSON-RPC 2.0 over stdio** (no unauthenticated TCP port; optional MCP adapter wrapper later!). Designed so AI agents don't dump entire repositories into context windows:

| Method | Purpose | Token-Efficiency Design |
|---|---|---|
| `project/map` | Dependency DAG, modules, targets, public item names (signatures only, **no bodies!**) | Returns compact architectural index (<5% of full source size) |
| `symbol/inspect` | Exact signature, docs, ownership modes, `DefId`, file span, direct callers/callees | Single symbol slice instead of whole file |
| `code/slice` | AST-bounded source window for one `fn`/`struct` + minimal imported type defs | Eliminates irrelevant boilerplate & giant unrelated files |
| `diag/check` | Incremental Salsa diagnostics (JSON v1) with optional `since_rev` delta | Only changed diagnostics returned |
| `patch/preview` | Apply AST/symbol-addressed edit in memory overlay; return diff + diagnostic delta | Zero disk risk before commit |
| `patch/apply` / `patch/rollback` | Transactional atomic write / exact SHA-256-verified undo | Auditable, reversible |
| `preview/snapshot` | Render target UI screen to SVG/JSON Layout IR + `warnings[]` | Visual verification without emulator |

**Secret Redaction:** Agent API automatically masks `.env*`, credential-flagged files, and `Secret<T>` fixture values unless explicitly bypassed by the local user.

---

## PART B — Nexa Studio & Ecosystem Plan (Workstream 13)

Separating **MVP tooling** (must stay lightweight and work in ANY editor like VS Code / Neovim / Zed!) from **long-term Nexa Studio** ambitions prevents building an IDE before the language works.

| Tool / Subsystem | MVP Scope (Phases 06–11) | Long-Term Ambition (Phase 12+ / Post-v1.0) | Priority |
|---|---|---|---|
| **LSP Server (`nexa-lsp`)** | **LSP 3.17 core** over stdio: diagnostics (pull/push), hover, go-to-def, find refs, semantic tokens, `nexa fmt`, T1 quick fixes | Full **LSP 3.18** [1](https://safeguard.sh/resources/blog/language-server-protocol-lsp-explained-json-rpc-and-editor-trust) (inline completions, multi-range format, snippet edits), cross-language NIDL jump-to-def | **High (MVP 5)** |
| **Editor** | Thin **VS Code / Neovim / Zed extension** launching `nexa-lsp` + preview panel (reuse mature editors!) | **Nexa Studio** dedicated lightweight workbench wrapping editor + preview + inspector + agent log | Low (post-MVP) |
| **Debugger (DAP)** | Phase 5/12 emits clean DWARF line tables; use `gdb`/`lldb` directly | Thin **DAP adapter** over LLDB/GDB with Nexa value pretty-printers (`String`, `Vec`, `Option`, `Result`, async frames) | Medium (Ph 12+) |
| **Profiler** | `nexa build --timings` JSON + Linux `perf` / Android `simpleperf` docs | Integrated flamegraphs, allocation tracker, `Shared<T>` cycle/leak viewer, frame-jank timeline | Medium (Ph 12+) |
| **Component Inspector** | JSON tree + bounds overlay in local **Preview Web Viewer** (Phase 10) | Bidirectional live inspector attached to running Android debug build | Medium (Ph 10 → Post) |
| **TUI & SVG Preview / Web Viewer** | **Full headless MVP 4** (`nexa preview --mode tui\|svg\|web`) | Side-by-side multi-device/RTL/font-scale matrix + visual diff PR bot | **High (MVP 4)** |
| **Testing Framework** | Built-in `nexa test` (unit, integration, golden SVG/HIR, ASan runner) | Property-based testing, mutation testing, snapshot blessing UI, coverage reports | **High (MVP 1)** |
| **Doc Generator (`nexa doc`)** | Markdown-based static HTML generator rendering Pro/Compact toggle signatures (Ph 11) | Searchable hosted docs, runnable doctests, NIDL cross-language doc tabs | Medium (Ph 11+) |
| **Package Manager & Registry** | Local path deps + `nexa.toml`/`nexa.lock` (MVP 1); **Git/HTTP read-only mirror + PubGrub** (Ph 11) | Signed public registry (Sigstore + SLSA v1.2, namespace scoping, yank/audit API) | Staged (Ph 6 → 11 → Post) |
| **Plugin System** | **Wasmtime / WASI 0.3** sandboxed `nxr-plugin` (Ph 7b/11) | Marketplace of verified sandboxed linters, adapters, preview renderers | Medium (Ph 11+) |
| **Compatibility Registry** | Checked-in JSON compat matrix (Ph 11–12) | Live signed index consumed by `nexa doctor` & `nexa audit` | Low-Med (Ph 12+) |

---

## Sources

1. LSP 3.18 & DAP Overview — <https://safeguard.sh/resources/blog/language-server-protocol-lsp-explained-json-rpc-and-editor-trust>
