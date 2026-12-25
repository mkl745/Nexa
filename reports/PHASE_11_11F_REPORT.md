# Phase 11F Completion Report (`11F-lsp-dbg` — W7 LSP L1/L2/L3 + Honest D1 Debug + Honest P1 Profiler)

## 1. Status & Branch Context

- **Work item:** Phase 11 — `11F-lsp-dbg` (Workstream 7: LSP 3.17/3.18 Stages L1+L2+L3, Honest Stage D1 Debug Info & `nexa debug --status`, Honest Stage P1 Profiler Telemetry & Linux `perf` Probe).
- **Repository / Branch:** `mkl745/Nexa` on `arena/74fa198f-nexa` (PR #46 `OPEN`, branched from `2e24431ef39651d2f42c7e2aa51943c7cecf9c02` of `main`).
- **Status:** **COMPLETE** — All four incremental steps (`11F-lsp-core`, `11F-dbg-prof`, `11F-studio-l3`, `11F-docs-report`) implemented, verified across Rust `1.97.0` and `1.100.1`, and pushed to `origin/arena/74fa198f-nexa`. Stopping here per milestone boundary (do NOT start `11G-plugin`).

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
  - **Commits:** `6de7e98`, `1f45f08` (pushed to `origin/arena/74fa198f-nexa`).

### Step 2 (`11F-dbg-prof`) — Honest Stage D1 Debug Info & Stage P1 Profiler Telemetry

- **Delivered (zero frozen-crate edits, zero new external dependencies):**
  - **Stage D1 (`nexa.debug.map/v1`, `nexa debug --status [--json]`, optional `gdb`/`lldb` probe):**
    - `compiler/nexa-codegen-c/src/debug_map.rs`: deterministic `nexa.debug.map/v1` (`DEBUG_MAP_SCHEMA_V1`, `SourceToCLine`, `DebugSymbolEntry` with `inspectable_in_host_debugger: false`, `DebugMapManifest::build_debug_map` parsing `#line <n> "<path>"` directives + `VerifiedMir` symbols + explicit `limitations` & `unavailable_in_debug_info`, `to_json`), exported via `emit_c11_with_debug_map` and re-exported from `nexa-codegen-c`.
    - `compiler/nexa-build/src/debug_status.rs`: deterministic `nexa.debug.status/v1` (`DEBUG_STATUS_SCHEMA_V1`, `DebugStatusReport::probe_host`, `probe_host_debugger` for optional `gdb`/`lldb`, honest `false` flags for `nexa_variable_inspection`, `ownership_state_inspection`, `async_task_stack_decoding`, `dap_server`, `ui_state_debugger`).
    - `compiler/nexa-build/src/sdk.rs`: informational optional `host debugger (gdb/lldb)` (`ok: true`) and `host profiler (linux perf)` (`ok: true`) checks in `nexa doctor` — never fails `DoctorReport::all_ok()` when optional tools are absent.
    - `nexa build --debug-map <path>` (single-file and package mode) and automatic sibling `<meta_path>.debug-map.json` on Debug `--emit-meta` (keeping `ArtifactMetadata::to_json()` byte-compatible).
    - `nexa debug --status [--json]` reports honest Stage D1 capability status; any non-status `nexa debug ...` invocation (including `--dap`) fails with `E0847` and exit `1`.
  - **Stage P1 (`nexa.profile.build/v1`, `--timings`, honest Linux `perf` CPU profiler, `E0847`):**
    - `compiler/nexa-build/src/codes.rs`: added `E0847`.
    - `compiler/nexa-build/src/profiler.rs`: deterministic `nexa.profile.build/v1` (`host_specific_timing: true`, `excluded_from_reproducibility_and_cache_keys: true`, `BuildPhaseTimingsMs`, `read_peak_rss_bytes` from `/proc/self/status` `VmHWM`, `hash_build_inputs`, `probe_linux_perf` checking Linux + `perf` on `PATH` + `perf --version` + `/proc/sys/kernel/perf_event_paranoid` + non-destructive `perf record` probe, `run_cpu_profile` executing real `perf record -g` + `perf report --stdio` when permitted or failing with `E0847` exit `1` and zero fabricated output when absent/blocked).
    - Wired wall-clock timings & `debug_map_json` into `CodegenOutput`, `CompileSuccess`, `TargetOutcome`, `file_mode::cmd_build`, `main::cmd_build` (`--debug-map <path>`, `--timings <path>`), and new module `compiler/nexa/src/debug_profile_cli.rs` (`nexa debug`, `nexa profile --build`, `nexa profile cpu`, and honest `E0847` exit `1` on `heap`, `ui`, `preview`, `interpreted`, `mocked`, `static-analysis`).
    - Verified determinism & cache-key regression guard: `--debug-map` and `--timings` / `emit_debug_map` produce byte-for-byte identical binaries and identical `cache_key()`.
- **Verification (Rust `1.97.0` & Rust `1.100.1`):**
  - `nexa-codegen-c` unit tests: `2 passed / 0 failed` (`debug_map` `#line` parsing + honest limitations + stripped release mode).
  - `nexa-build` unit tests: `42 passed / 0 failed` (incl. `debug_status` & `profiler` unit tests & `doctor` optional probes).
  - `nexa --test debug_profile_cli`: `8 passed / 0 failed` (Stage D1 status + DAP `E0847` rejection + `doctor` + `--debug-map`/`--emit-meta` sibling + determinism/cache-key invariance + `profile --build` + honest `profile cpu` `E0847` with zero fabricated output + deferred/simulated `E0847` negative suite).
  - Existing `nexa --test cli_tests` (`25/0`), `nexa --test lsp_cli` (`2/0`), `nexa-build --tests` (`42/0`): all green on both Rust `1.97.0` and Rust `1.100.1`.
  - `cargo clippy --offline -p nexa-codegen -p nexa-codegen-c -p nexa-build -p nexa --all-targets -- -D warnings` clean; `cargo fmt` clean; 0-line frozen-crate diff vs `9dcc173`.
  - **Commit:** `61ae28d` (pushed to `origin/arena/74fa198f-nexa`).

### Step 3 (`11F-studio-l3`) — Nexa Studio Stage L3 Integration

- **Delivered (zero frozen-crate edits, zero new external dependencies):**
  - `tools/nexa-preview/src/studio.rs`:
    - Added structured Stage L3 document types (`RecoveryEntryDoc`, `LspCapabilityDoc`, `LspEditorDoc`, `RECOVERY_SCHEMA = "nexa.studio.recovery/v1"`, `LSP_EDITOR_SCHEMA = "nexa.studio.lsp/v1"`) preserving `nexa-preview`'s zero-compiler-internals boundary.
    - Upgraded **Recovery history** panel (Section 10): renders real `.nexa/agent-tx/audit.jsonl` `nexa.nacr.audit/v1` records (chronological, HTML-escaped on every field, bounded to last 128 entries) and displays an honest empty state when absent or empty — never fabricating recovery entries.
    - Upgraded **Editor (LSP)** panel (Section 11): surfaces real Stage L1+L2 `nexa lsp` capability matrix (`nexa.studio.lsp/v1`), explicitly listing unsupported/deferred capabilities (`dapServer: false`, `callHierarchyProvider: false`, `semanticTokensProvider: null`, `uiStateDebugger: false`) while preserving Studio's read-only boundary (`OQ-UI-22` and `OQ-PRV-02` OPEN).
    - Preserved ALL security & trust invariants verbatim: `127.0.0.1` bind only, per-session CSPRNG token (never in document bytes), strict CSP (`default-src 'self'; script-src 'self'; object-src 'none'`), script-free & inline-style-free HTML, `escape_html` on all untrusted inputs (including hostile audit log fields), `sanitize_svg` on SVG, and `ADR-0031` mode badges on every section.
    - Updated `deferred_panels_are_honestly_marked_unavailable` to `recovery_and_editor_panels_are_honest_when_empty_and_render_real_data_when_present` (covering empty honesty, live LSP capability matrix, and XSS neutralization in audit entries) and deliberately updated golden bundle hash from `4c4e3af533427275c959764635611fd6023f83622e01a2e353c00b2350ae99a6` to `f86ef2e185d2a756fbb8a35aec662b5184186f7858073281b4b955f87d704097`.
  - `compiler/nexa/src/file_mode.rs::cmd_studio`: loads real `.nexa/agent-tx/audit.jsonl` via `nexa_recovery::TxStore::open(&ws_root)` and projects live Stage L1+L2 capabilities directly from `nexa_lsp::LspServer::new(...).build_capabilities_json()`.
  - Added end-to-end integration & security regression suite `compiler/nexa/tests/studio_l3_cli.rs` (`3 passed / 0 failed`) and updated `compiler/nexa/tests/cli_tests.rs` (`25 passed / 0 failed`).
  - Updated `docs/tooling/STUDIO.md`.
- **Verification (Rust `1.97.0` & Rust `1.100.1`):**
  - `nexa-preview` unit tests: `62 passed / 0 failed` (incl. all 8 Studio determinism, XSS, CSP, traversal, token-secrecy, and Stage L3 tests).
  - `nexa --test studio_l3_cli` (`3/0`) and `nexa --test cli_tests` (`25/0`): verified green on BOTH Rust `1.97.0` and Rust `1.100.1`.
  - `cargo clippy --offline -p nexa-preview -p nexa --all-targets -- -D warnings` clean; `cargo fmt` clean.
  - **Commit:** `1aabe7f` (pushed to `origin/arena/74fa198f-nexa`).

### Step 4 (`11F-docs-report`) — Dual-Toolchain Workspace Verification & Acceptance Summary

- **Full dual-toolchain verification (at `1aabe7f` + final doc updates):**
  - **Rust `1.97.0`** (`/tmp/arena-rust-197/prefix/bin`, `--offline`):
    - `cargo fmt -p nexa-lsp -p nexa-codegen -p nexa-codegen-c -p nexa-build -p nexa-preview -p nexa -- --check`: **0 diffs** (exit `0`).
    - `cargo clippy --offline --workspace --all-targets -- -D warnings`: **0 warnings, 0 errors** across the entire workspace (exit `0`).
    - `cargo test --offline --workspace --lib --tests`: **`1,205 passed / 0 failed`** across **117 suites** (`+27` new tests and `+5` new test suites vs baseline `1,178/0` across 112 suites; zero regressions).
  - **Rust `1.100.1`** (`/tmp/rust-100-inst/rust/bin`, `--offline`, `RUSTFLAGS`/`RUSTDOCFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"`):
    - `cargo test --offline --workspace`: **`1,205 passed / 0 failed`** across **117 unit/integration suites**, plus **4 workspace doctests** (`nexa_async` 1, `nexa_pkg` 2, `nexa_runtime_core` 1; **70 doctests** across all 35 workspace+vendor crates) — **`1,209 passed / 0 failed`** across 149 suites (`1,275/0` incl. vendored doctests; zero regressions).
  - **Live CLI smoke verification (`nexa` built binary):**
    - `nexa debug --status --json` -> `nexa.debug.status/v1` with honest `dap_server: false`, `nexa_variable_inspection: false`, `ownership_state_inspection: false`, `async_task_stack_decoding: false`, `ui_state_debugger: false`.
    - `nexa debug --dap` -> `error[E0847]`, exit `1`.
    - `nexa profile --build --json examples/native/01_hello.nx` -> `nexa.profile.build/v1` with `host_specific_timing: true`, `excluded_from_reproducibility_and_cache_keys: true`, `peak_rss_bytes`, `artifact_sha256`.
    - `nexa profile cpu -- /bin/true` (restricted sandbox without `perf`) -> `error[E0847]`, exit `1`, zero fabricated output.
    - `nexa profile heap` -> `error[E0847]`, exit `1` (`OQ-ALLOC-01` OPEN).
    - `nexa doctor` -> `all checks passed` with optional `host debugger (gdb/lldb)` and `host profiler (linux perf)` reported honestly (`ok: true`).
- **Frozen-crate & dependency boundary verification:**
  - `git diff --stat 9dcc173 -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir` -> **0 lines changed**.
  - `git diff --stat 2e24431 -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir` -> **0 lines changed**.
  - `Cargo.lock` diff vs `24ca95e`: adds only workspace member `nexa-lsp 0.1.0` (**0 new external crates**).

## 5. Acceptance Criteria Checklist (Phase 11F — `LSP_DEBUGGER_PROFILER.md §8` & `PHASE_11_PLAN.md §3`)

1. **Headless LSP protocol suite:** Verified — `compiler/nexa-lsp/tests/lsp_protocol.rs` (5/0) + `compiler/nexa/tests/lsp_cli.rs` (2/0) cover `initialize`, `didOpen`/`didChange` (full & incremental UTF-16/UTF-8), `publishDiagnostics`, `documentSymbol`, `workspace/symbol`, `hover`, `definition`, `references`, `completion`, `signatureHelp`, `documentHighlight`, `codeAction` (`T1`/`T2`, `T3` excluded), approval-gated `prepareRename`/`rename` (refusing `extern "C"`, `#[repr(C)]`, NIDL, Core-fenced), `inlayHint`, trivia-preserving `formatting`/`rangeFormatting`, and `-32601 MethodNotFound` for unsupported methods.
2. **Honest capability flags & negative tests:** Verified — `nexa debug --status --json` reports `dap_server: false` & no Nexa variable/ownership/UI inspection; `nexa debug --dap` fails `E0847` exit `1`; `nexa lsp --no-formatting` / `enableFormatting: false` advertises `documentFormattingProvider: false` and returns `-32601`; `nexa profile cpu` fails `E0847` exit `1` with zero fabricated output when `perf` is absent/restricted; `nexa profile heap|ui|preview` fail `E0847` exit `1`.
3. **Security boundary:** Verified — `nexa lsp` uses `stdio` only (no TCP socket bound); Studio (`nexa studio` & `--serve`) retains `127.0.0.1` bind only, per-session CSPRNG token (absent from document bytes), strict CSP (`default-src 'self'; script-src 'self'; object-src 'none'`), script-free HTML, HTML/SVG sanitization (including hostile `.nexa/agent-tx/audit.jsonl` fields), and `ADR-0031` mode badges on every section.

## 6. Preserved OPEN Questions, Deferred Scope & Milestone Boundary

- **Preserved OPEN OQs (untouched, never silently closed):** `OQ-UI-22`, `OQ-UI-23`, `OQ-UI-21`, `OQ-UI-16`, `OQ-PRV-01..04`, `OQ-LAY-*`, `OQ-RND-*`, `OQ-A11Y-05`, `OQ-TXT-*`, `OQ-GFX-02/03`, `OQ-LSP-01..02`, `OQ-CMP-*`, `OQ-PKG-*`, `OQ-REG-*`, `OQ-EDT-*`, `OQ-AGT-*`, `OQ-REC-*`, `OQ-ALLOC-01`.
- **Explicitly deferred (NOT implemented in 11F):**
  - Stage D2 DAP server (`nexa dap`) — rejected cleanly with `E0847`.
  - Stage P2 runtime heap/UI profilers (`nexa profile heap|ui`) — rejected cleanly with `E0847`.
  - Native UI state debugging & writable Studio editor — `OQ-UI-22` & `OQ-PRV-02` remain OPEN.
  - `nexa-query` Salsa-style incremental engine & native LLVM/Cranelift DWARF emitter — `OQ-LSP-01` & `OQ-LSP-02` remain OPEN.
- **Next milestone:** `11G-plugin` (W9 Plugin Sandboxing + W6 local registry protocol conformance) — **NOT started** per Phase 11F STOP boundary.
