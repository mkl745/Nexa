# Phase 11F Completion Report (`11F-lsp-dbg` — W7 LSP L1/L2/L3 + Honest D1 Debug + Honest P1 Profiler)

## 1. Status & Branch Context

- **Work item:** Phase 11 — `11F-lsp-dbg` (Workstream 7: LSP 3.17/3.18 Stages L1+L2+L3, Honest Stage D1 Debug Info & `nexa debug --status`, Honest Stage P1 Profiler Telemetry & Linux `perf` Probe).
- **Repository / Branch:** `mkl745/Nexa` on `arena/74fa198f-nexa` (PR #46 `OPEN`, branched from `2e24431ef39651d2f42c7e2aa51943c7cecf9c02` of `main`).
- **Status:** **IN PROGRESS** — Step 1 (`11F-lsp-core`) complete; Steps 2–4 (`11F-dbg-prof`, `11F-studio-l3`, `11F-docs-report`) pending.

## 2. Verified Baseline (Start of Phase 11F, commit `24ca95e` — Phase 11E HEAD)

- **Checkout alignment:** Aligned safely to `origin/arena/74fa198f-nexa` (`24ca95e`, working tree clean, zero history rewrite).
- **Frozen core crates (`compiler/nexa-parser`, `compiler/nexa-sema`, `compiler/nexa-hir`):** 0-line diff vs `9dcc173`.
- **Baseline tests:**
  - Rust `1.97.0` (`--offline`): `80 passed / 0 failed` (`nexa-build` 38 + `nexa-adapter` 16 + `nexa-pkg` 24 + `nexa --test pkg_cli` 2); full `--workspace --lib --tests`: `1,178 passed / 0 failed across 112 suites`.
  - Rust `1.100.1` (`--offline`): `80 passed + 2 doctests / 0 failed` (`nexa-build` + `nexa-adapter` + `nexa-pkg` + `nexa --test pkg_cli`).

## 3. Normative Scope & Frozen-Crate Compliance

- **Normative specs:** `docs/architecture/PHASE_11_PLAN.md` §3 (`11F-lsp-dbg`), `docs/tooling/LSP_DEBUGGER_PROFILER.md`, `docs/decisions/ADR-0045-lsp-dap-profiler-honest-capability-staging.md`, `docs/tooling/STUDIO.md`.
- **Frozen-crate & ADR allowlist:** **ZERO modifications** to frozen `compiler/nexa-parser`, `compiler/nexa-sema`, or `compiler/nexa-hir`. **ZERO new external dependencies** (pure Rust + existing workspace crates).

## 4. Incremental Steps & Commits

### Step 1 (`11F-lsp-core`) — Stdio LSP 3.17/3.18 Server (`compiler/nexa-lsp` + `nexa lsp`)

- **Delivered:**
  - New workspace crate `compiler/nexa-lsp` (`#![forbid(unsafe_code)]`, `#![warn(missing_debug_implementations)]`, zero external dependencies):
    - `position.rs`: authoritative UTF-8 byte spans ↔ LSP 3.17/3.18 `utf-16` and negotiated `utf-8` positions (verified with 2-, 3-, and 4-byte UTF-8 / UTF-16 surrogate pairs) + RFC 3986 `file://` URI conversion.
    - `transport.rs`: strict `Content-Length` framed JSON-RPC 2.0 over `stdio` with `8 MiB` message cap and strict UTF-8/JSON validation (no TCP socket bound).
    - `workspace.rs`: in-memory document store (`didOpen`, full & incremental `didChange`, `didSave`, `didClose`) + bounded workspace `.nx` discovery and stateless analysis snapshots consuming frozen `nexa-parser` / `nexa-sema` strictly via public APIs (never silently writing unsaved editor buffers to disk).
    - `features.rs` & `server.rs`:
      - **Lifecycle & honest capability advertisement:** `initialize`, `initialized`, `shutdown`, `exit` (`0` clean after `shutdown`, `1` abnormal without `shutdown`); explicit `false` / `null` flags for unsupported capabilities (`callHierarchyProvider`, `typeHierarchyProvider`, `semanticTokensProvider`, `codeLensProvider`, `executeCommandProvider`, `experimental.{dapServer,nexaVariableInspection,ownershipStateInspection,uiStateDebugger}`) and `-32601 MethodNotFound` for unsupported requests.
      - **Stage L1:** `textDocument/didOpen|didChange|didSave|didClose` -> `textDocument/publishDiagnostics` (verbatim `nexa-diag` codes/severity/range/relatedInformation/codeDescription), `documentSymbol`, `workspace/symbol` (bounded), `hover` (signature, inferred/declared type, ownership mode, doc comment), `definition`, `references` (`includeDeclaration`).
      - **Stage L2:** `completion` (scope-aware, member `.`, path `::`, keywords), `signatureHelp` (active parameter & `borrow`/`mut`/`take` ownership modes), `documentHighlight`, `codeAction` (`T1` preferred, `T2` explicitly labeled `[Review required — T2]`, **`T3` and `T0` NEVER offered**), approval-gated `prepareRename`/`rename` (backed by `nexa-edit::rename_symbol`; refuses `extern "C"`, `#[repr(C)]`, NIDL, and `ADR-0034` Core-fenced symbols; returns `WorkspaceEdit` + `nexa.semantic_edit.plan/v1` approval metadata without mutating disk), `inlayHint` (Compact inferred local/return types), and trivia-preserving comment-conserving `formatting`/`rangeFormatting` backed strictly by `nexa-edit::format_affected_region` (never calling comment-dropping `nexa_format::format_program`; `--no-formatting` / `enableFormatting: false` advertises `documentFormattingProvider: false` and rejects with `-32601`).
  - CLI command `nexa lsp [--root <dir>] [--no-formatting] [--surface compact|pro|mixed]` wired in `compiler/nexa/src/main.rs` and documented in `docs/tooling/CLI.md`.
- **Verification (Rust `1.97.0` & Rust `1.100.1`):**
  - `nexa-lsp` unit tests: `3 passed / 0 failed` (`position` UTF-16/UTF-8/URI, `transport` framing).
  - `nexa-lsp` headless JSON-RPC protocol client suite (`tests/lsp_protocol.rs`): `5 passed / 0 failed` (full L1+L2 protocol suite, UTF-16 multibyte incremental `didChange` & diagnostics, negative tests for `documentFormattingProvider: false` / `-32601` / DAP refusal / `extern "C"` & `#[repr(C)]` rename refusal / comment conservation, framed stdio session, `codeAction` T1/T2/T3 exclusion).
  - `nexa --test lsp_cli`: `2 passed / 0 failed` (real OS pipe spawn of `nexa lsp` and `nexa lsp --no-formatting`).
  - `cargo clippy --all-targets -- -D warnings` clean; `cargo fmt` clean.
