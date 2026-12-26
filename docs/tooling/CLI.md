# Nexa CLI

`nexa` supports package workflows and legacy single-file workflows. Run `nexa --help` for the current flag list.

## Commands

- `nexa new <dir> [--template cli|lib] [--surface compact|pro]` creates a project. `server` is intentionally not available until its runtime/profile exists.
- `nexa init [dir]` initializes a project in an existing directory.
- `nexa check [path] [--diagnostic-format text|json] [--repair=off|syntax|suggest] [--keep-going]` checks a package or `.nx` file without emitting native code. `--keep-going` isolates independent units (Stage C) while preserving all failed-unit diagnostics and reporting `skipped_due_to` blast radii; it exits `1` unless every unit completes cleanly.
- `nexa build [path] [OPTIONS] [--repair=off|syntax|suggest]` builds declared targets. Progress/status messages go to stderr; successful builds leave stdout empty. Production builds require `COMPLETE` (`release_eligible: true`): `nexa build` never emits partial binaries, never writes production CAS on non-`COMPLETE` states (writing isolated metadata only under `.nexa/partial/`), refuses `--allow-partial` with `E0850` and exit `1`, and exits `1` on any compilation failure.
- `nexa run [path] [OPTIONS] [-- <args...>]` builds and runs the selected binary.
- `nexa test [path] [--lib|--bin <name>] [--filter <substring>]` builds and runs a test harness. The CLI reports the aggregate summary.
- `nexa fmt [--surface compact|pro|mixed] [--check|--stdout] <file.nx>` formats in place by default, checks formatting, or prints formatted output. **Fail-closed on comments (PD-10):** if the input contains any `//`/`///`/`/* */` comment, whole-file formatting refuses in every mode (non-zero exit, file untouched, nothing printed) because the canonical AST printer cannot preserve comments (`OQ-EDT-01` remains OPEN). Comment-free files format canonically as before; localized LSP/agent formatting preserves comments (ADR-0042).
- `nexa clean [path] [--all]` removes the project's `target/` and `.nexa/partial/`; `--all` additionally clears the Nexa CAS. Source files and `.nexa/agent-tx/` audit/snapshot history are never deleted by `nexa clean`.
- `nexa doctor [--cc <path>] [--target <triple>]` checks the native toolchain and cache setup.
- `nexa targets` lists supported targets; `nexa tokens` and `nexa parse` provide frontend inspection.
- `nexa fetch [--locked|--offline|--frozen] [--target <triple>] [--registry alias=file://...] [--require-signatures] [--json] [path]` resolves package dependencies via the clean-room PubGrub CDCL solver and local `nexa-index/v1` `file://` mirrors, verifies SHA-256 digests, safely unpacks `.nxpkg` archives into `target/nexa/pkg-cache/` with zero code execution, and writes `nexa.lock` v2 atomically.
- `nexa update [pkg] [--dry-run] [--minimal-versions] [--allow-recent] [--deny-yanked] [--registry alias=file://...] [--json] [path]` re-resolves dependencies (or a single named package) and atomically updates `nexa.lock` v2 (or previews changes with `--dry-run`).
- `nexa vendor [--out <dir>] [--locked|--offline|--frozen] [--target <triple>] [--registry alias=file://...] [--json] [path]` materializes a deterministic, self-contained, air-gapped `nexa-index/v1` mirror with `vendor-manifest.json`.
- `nexa audit [--deps|--unsafe|--licenses|--permissions|--plugins] [--deny-vulnerable] [--offline|--frozen] [--registry alias=file://...] [--json] [path]` performs read-only supply-chain, advisory (`--deny-vulnerable` / `[security] advisory-policy`), `unsafe`/`extern`/`#[link]`/`.nidl` AST, SPDX 2.x license (`nexa.audit.licenses/v1`), transitive capability permission, and local plugin audit-log summary audits (`nexa.plugin.audit.summary/v1`, reading `.nexa/audit/plugins.jsonl`) emitting `nexa.audit.report/v1` JSON. Policy violations exit `1` (`E0842`/`E0843`).
- `nexa plugin list|info|verify|trust|revoke [args] [--json]` manages optional plugins (`docs/tooling/PLUGIN_SECURITY.md`, `ADR-0046`, `compiler/nexa-plugin`):
  - In default builds (without `--features plugins`), every `nexa plugin ...` subcommand fails closed with `E0846` (`PLG_PLUGIN_FEATURE_DISABLED`, exit `1`; JSON diagnostic with `--json`), preserving mandatory optionality (Contract §6).
  - When built with `--features plugins` (which depends on optional `nexa-plugin`), `nexa plugin list [--dir <plugins_dir>] [--json]` inspects declared plugins read-only, `nexa plugin info <manifest.json> [--json]` validates and displays `nexa.plugin.manifest/v1`, `nexa plugin verify <manifest.json> [--wasm <file.wasm>] [--trust-plugin-sha256 <digest>] [--revocation <file.json>] [--dir <plugins_dir>] [--json]` runs strict manifest/Wasm binary/trust/revocation verification (failing closed on untrusted/revoked plugins), `nexa plugin trust --approve-local <manifest.json> --wasm <file.wasm> --store <file.json> [--json]` pins an explicit local approval record, and `nexa plugin revoke --wasm-sha256 <digest> --reason <text> --store <file.json> [--json]` appends/updates a monotonic `nexa.plugin.revocation/v1` file.
  - Neither default nor `--features plugins` builds `nxr-core` or `nexa-build` against `nexa-plugin` or Wasmtime; WASI 0.3 Wasmtime execution fails closed with `E0846` (`PLG_ENGINE_UNAVAILABLE`) because Wasmtime is not vendored offline (`docs/release/WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md`, `ADR-0046`).
- `nexa query <deps|targets|symbols> [--features a,b] [--all-features] [--target <triple>] [--path <file>] [--registry alias=file://...] [--json] [path]` emits deterministic dependency DAGs (`nexa.query.deps/v1`), buildable targets (`nexa.query.targets/v1`), or read-only symbol outlines (`nexa.query.symbols/v1`, enforcing workspace root containment).
- `nexa adapter compat <dir> [--target-nexa <ver>] [--framework-ver <v>] [--require-verified] [--registry-json] [--json]` checks adapter manifests in `<dir>` against Nexa and framework SemVer ranges, emits `nexa.adapter.compat/v1` (or `nexa.compat.registry/v1` with `--registry-json`), enforces `ADR-0007` C-ABI/sandboxed-Wasm invariants, and never reports `experimental` or `designed` adapters as verified-compatible (`--require-verified` exits `1` with `E0848` on non-verified adapters).
- `nexa compat check|manifest [path] [--target-edition <ed>] [--target-compiler <ver>] [--target <triple>] [--adapters <dir>] [--registry alias=file://...] [--emit-manifest] [--json]` checks language edition (`E0807`), compiler version range (`E0848`/`W0802`), Compact/Pro surfaces, target verification honesty (`targets_declared` vs `targets_verified`), lockfile & dependency compatibility, optional adapters, and read-only `#[deprecated]` usages (`W0801`/`W0803`/`I0801`), emitting `nexa.compat.check/v1` or `nexa.compat.manifest/v1` (exit `0` compatible, `1` breaking incompatibility, `2` usage error).
- `nexa migrate [path] --check|--dry-run|--apply [--approve] [--to-edition <ed>] [--target <triple>] [--json]` and `nexa migrate rollback <tx_id> [path] [--json]` run deterministic, byte-reversible, comment-preserving `T1` migrations via `nexa-edit` and `.nexa/agent-tx/` (`nexa.migrate.report/v1`). `--check` exits `0` when clean, `1` on breaking incompatibilities (`E0807`/`E0848`), and `2` when breaking-free deterministic `T1` migrations are available. `--dry-run` previews without modifying disk; `--apply` commits eligible `T1` renames / `nexa.lock` v1→v2 upgrades atomically with 100% comment conservation and `nexa.nacr.audit/v1` audit records, while holding heuristic `T2` edits for manual review and hard-blocking `T3` / FFI / `unsafe` / security-sensitive and `ADR-0034` Core fences even with `--approve`. `rollback <tx_id>` verifies pre-image SHA-256 and restores exact original bytes.
- `nexa preview <file.nx> --component <name> [--allow-partial] [OPTIONS]` evaluates a deterministic UI preview. With `--allow-partial`, Stage C component isolation renders an unaffected component closure as labeled `PREVIEW_ONLY` (`provenance.incomplete = true`, `ADR-0031`) only when the requested root component itself is usable (exit `0`); if the root component fails or depends on a broken component, it exits `1`.
- `nexa repair status|diff|apply|rollback|audit [OPTIONS]` inspects and manages NACR Stage E transactions stored in `.nexa/agent-tx/` (`status [--json]`, `diff <tx_id>`, `apply <proposal_id> [--approve] [--approval-token <tok>]`, `rollback <tx_id>` with pre-image SHA-256 verification refusing manual user edits with `AGT_PREIMAGE_MISMATCH`, and `audit [--since <tx_id>] [--json]` emitting `nexa.nacr.audit/v1`).
- `nexa agent serve [--root <dir>] [--allow-writes] [--offline]` starts the Agent API JSON-RPC 2.0 server over `stdio` NDJSON (`docs/tooling/AGENT_API.md`). Startup diagnostics go strictly to `stderr`, canonical JSON-RPC responses go to `stdout`, no TCP socket is bound, and EOF exits `0`. By default (`mode=read_only`), only the 17 read-only methods (plus `build/incremental(repair="suggest")` and `preview/request(allow_partial=true)`) are enabled and mutating calls fail closed with `AGT_WRITES_DISABLED` (`-32003`). With `--allow-writes` (`mode=write_enabled`), all 21 methods are enabled (`edit/refactor`, `patch/preview`, `patch/apply`, `patch/rollback`, and NACR `build/incremental(repair="syntax")`), strictly enforcing ADR-0009 (`T1` auto-apply, `T2` explicit `approved`/`approval_token` required else `AGT_APPROVAL_REQUIRED`, `T3` always blocked `AGT_TIER3_BLOCKED`), ADR-0034 Core ownership fences (`AGT_CORE_WRITE_GATED`), pre-image SHA-256 checks (`AGT_PREIMAGE_MISMATCH`), and atomic `.nexa/agent-tx/` rollback.
- `nexa lsp [--root <dir>] [--no-formatting] [--surface compact|pro|mixed]` starts the LSP 3.17/3.18 JSON-RPC 2.0 language server strictly over `stdio` (`docs/tooling/LSP_DEBUGGER_PROFILER.md`, `ADR-0045`). Never binds a TCP socket. Implements Stage L1 (lifecycle, incremental UTF-16/UTF-8 `didOpen`/`didChange`/`didSave`/`didClose`, `publishDiagnostics`, `documentSymbol`, `workspace/symbol`, `hover`, `definition`, `references`) and Stage L2 (`completion`, `signatureHelp`, `documentHighlight`, `codeAction` offering T1 preferred / T2 review-required and never T3, approval-gated `prepareRename`/`rename` refusing `extern "C"`/NIDL/`#[repr(C)]` and `ADR-0034` Core fences, `inlayHint`, and trivia-preserving comment-conserving `formatting`/`rangeFormatting` backed by `nexa-edit::format_affected_region`). Passing `--no-formatting` (or `initializationOptions.enableFormatting = false`) advertises `documentFormattingProvider: false` and rejects formatting with `-32601`. Unsupported capabilities (including DAP/debugger commands) are advertised `false` and rejected with `-32601 MethodNotFound`.
- `nexa debug --status [--json]` reports honest Stage D1 debug capabilities (`nexa.debug.status/v1`): C11 `#line` directives, host `-g` symbols, deterministic `nexa.debug.map/v1`, and optional host `gdb`/`lldb` discovery. Native Nexa variable/ownership inspection, async stack decoding, UI state debugging, and DAP (`dap_server`) are explicitly reported `false`. Any non-status `nexa debug ...` invocation (such as `--dap`) fails honestly with `E0847` and exit `1`.
- `nexa profile --build [--timings <path.json> | --out <path.json>] [--json] [path] [BUILD OPTIONS]` compiles and emits real host-specific build-phase telemetry (`nexa.profile.build/v1`, `host_specific_timing: true`, `excluded_from_reproducibility_and_cache_keys: true`, peak RSS bytes from `/proc/self/status` `VmHWM`, `input_sha256`, `artifact_sha256`). Timings are strictly excluded from build cache keys, reproducibility hashes, and emitted binary bytes. `nexa profile cpu [--out <file>] [--json] -- <command> [args...]` probes Linux `perf` and `/proc/sys/kernel/perf_event_paranoid` first: when available and permitted, executes real `perf record -g` + `perf report --stdio` (`nexa.profile.cpu/v1`); when absent or blocked, fails cleanly with `E0847` and exit `1` without writing any fabricated output file. Deferred or simulated modes (`heap`, `ui`, `preview`, `interpreted`, `mocked`, `static-analysis`) fail explicitly with `E0847` and exit `1`.

A positional `.nx` path preserves single-file behavior (for example, `nexa build main.nx`). A directory, manifest path, or no path selects package mode. `--` separates compiler options from runtime arguments.

## Build options

Common options include `-o/--output`, `--emit bin|obj|staticlib|dylib|hir|mir|c`, `--emit-meta`, `--debug-map <path>` (writes deterministic `nexa.debug.map/v1`; Debug `--emit-meta` also writes sibling `<meta>.debug-map.json`), `--timings <path>` (writes host-specific `nexa.profile.build/v1`), `--release`, `--profile`, `--opt-level`, `--overflow`, `--sanitize`, `--strip`, `--no-line-directives`, `--target`, `--cc`, `--link-arg`, `--surface`, `--features`, `--all-features`, `--locked`, and `--no-cache`. `--emit hir|mir|c` writes text and bypasses the artifact cache. `--locked` rejects missing or stale lockfiles. Diagnostics can be emitted as text or JSON.

Exit codes: 0 success, 1 source/build/test failure, 2 usage or I/O failure, 101 assertion/panic termination, and 126 failure to execute a generated program.

## Recovery options (NACR, Phase 11C)

- `--repair=off|syntax|suggest` (default `off`; invalid values exit `2` without coercion):
  - `--repair=off`: strict default, zero source edits.
  - `--repair=syntax`: opt-in Stage A deterministic `T1` syntax repairs (pre-image snapshot + `nexa.nacr.audit/v1` logged in `.nexa/agent-tx/`). Never silently turns unfixable errors into exit `0`.
  - `--repair=suggest`: read-only Stage A/B advisory proposals (`T1`/`T2`, with `T3` / `ADR-0034` hard-blocked); never modifies source files. `T2` proposals apply only via `nexa repair apply <proposal_id> --approve`.
- `--keep-going` (on `nexa check`): isolates independent units while preserving all failed diagnostics and reporting `skipped_due_to`.
- `--allow-partial` (on `nexa preview`): allows Stage C/D labeled `PREVIEW_ONLY` (`provenance.incomplete = true`, `ADR-0031`) when unrelated components fail; refused on `nexa build` (`E0850`, exit `1`).

## Examples

```sh
nexa new hello
cd hello
nexa check
nexa build --release --locked
nexa run -- --version
nexa test --filter smoke
nexa clean
nexa check --keep-going
nexa check --repair=suggest main.nx
nexa check --repair=syntax main.nx
nexa repair status --json
nexa repair audit --json
nexa agent serve --root . --offline
nexa lsp --root .
nexa build --debug-map debug-map.json --timings timings.json
nexa debug --status --json
nexa profile --build --json
nexa profile cpu -- ./target/debug/hello
nexa adapter compat ./adapters --target-nexa 0.1.0 --json
nexa compat check --adapters ./adapters --emit-manifest --json
nexa migrate --check --json
nexa migrate --dry-run --json
nexa migrate --apply --json
nexa migrate rollback <tx_id> --json
nexa audit --plugins --json
nexa plugin list --json
```
