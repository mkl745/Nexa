# Nexa Agent API & Context-Efficient Operations (Phase 11 — Workstreams 1 & 2, normative)

> **Document Status:** Phase 11A design (2026-12-24) + **Phase 11B read-only implementation** (17 read-only methods, 7 context-efficient operations) + **Phase 11D write-gated implementation delivered** (`compiler/nexa-edit` + `compiler/nexa-agent` + `nexa agent serve [--allow-writes]`; all **21** Agent API methods, all **24** `nexa.*/v1` schema identifiers, ADR-0009/ADR-0034 write gates, atomic `.nexa/agent-tx/` apply/rollback, `symbols/changed(baseline_tx_id)`, and NACR `build/incremental` `repair: "suggest"` / `"syntax"`; see §9). Preserved OPEN questions (`OQ-UI-22`, `OQ-UI-23`, `OQ-PRV-01..04`, `OQ-AGT-01..03`, `OQ-EDT-01..02`, `OQ-REC-01..02`) remain **explicitly OPEN**.
> **Decisions:** [ADR-0009](../decisions/ADR-0009-agent-safety-and-auto-recovery.md), [ADR-0010](../decisions/ADR-0010-query-based-incremental-compilation.md), [ADR-0031](../decisions/ADR-0031-preview-trust-model-and-mandatory-mode-labelling.md), [ADR-0032](../decisions/ADR-0032-shared-preview-contract.md), [ADR-0034](../decisions/ADR-0034-core-ownership-debt-before-semantic-editing.md), [ADR-0041](../decisions/ADR-0041-agent-api-protocol-and-context-budgets.md), [ADR-0042](../decisions/ADR-0042-semantic-editing-and-source-preservation.md).
> **Related Specs:** [AGENT_ARCHITECTURE.md](../architecture/AGENT_ARCHITECTURE.md) (Phase 01 baseline), [SEMANTIC_EDITING.md](SEMANTIC_EDITING.md), [RECOVERY_ENGINE.md](../compiler/RECOVERY_ENGINE.md), [SECURITY_MODEL.md](../specification/SECURITY_MODEL.md), [COMPATIBILITY_STRATEGY.md](../specification/COMPATIBILITY_STRATEGY.md), [CLI.md](CLI.md), [STUDIO.md](STUDIO.md).
> **Reports:** `reports/PHASE_11_11A_DESIGN_REPORT.md`, `reports/PHASE_11_11B_REPORT.md`, `reports/PHASE_11_11D_REPORT.md`.

---

## 1. Scope, normative basis, and non-goals

### 1.1 What this document defines

This document specifies the structured, versioned **Nexa Agent API** (Phase 11 Workstream 1) and **Context-Efficient Operations** (Phase 11 Workstream 2) so AI coding agents, CI automation, Nexa Studio, and CLI consumers can inspect, query, validate, and propose audited edits on Nexa projects without dumping entire repositories or scraping unstructured terminal text.

It defines:

1. Transport, framing, security boundary, secret redaction, and error taxonomy (§2).
2. Versioned wire envelope, capability negotiation, and schema evolution rules (§3).
3. Normative schemas and semantics for all 12 Workstream 1 interfaces (§4).
4. Normative schemas, truncation/budget contracts, and response-efficiency rules for all 7 Workstream 2 context-efficient operations (§5).
5. Compatibility with existing repository crates, ADR-0034 Core write-gate boundaries, preview provenance, and preserved OPEN questions (§6–§7).

### 1.2 Normative basis — reuse existing compiler and tooling surfaces

The Agent API MUST NOT build a parallel parser, secondary typechecker, or disconnected preview evaluator. Every operation consumes the same authoritative compiler and toolchain crates already present in the repository:

| Surface | Authoritative crate / contract | Current repo state (2026-12-24) | Agent API usage |
|---|---|---|---|
| Source spans & line/col projection | `nexa-source` (`SourceMap`, `Span`, `FileId`) | Implemented (`SOURCE_SPANS.md`) | Authoritative UTF-8 byte spans `[start_byte, end_byte)` |
| Lexing, trivia & recovery nodes | `nexa-lexer`, `nexa-token`, `nexa-parser`, `nexa-ast` | Implemented (**frozen** per Phase 03) | Read-only inspection of AST, `recovered` flag, `Error` nodes, token leading trivia |
| Semantic model & types | `nexa-sema` (`SemanticModel`, `SymbolTable`, `TypeInterner`) | Implemented (**frozen** per Phase 04) | Read-only symbol lookup, signatures, resolutions, `expr_types`, `call_resolutions`, `components` |
| Structured diagnostics | `nexa-diag` (`Diagnostic`, `schema_version: 1`, `RepairTier::{T0..T3}`, `Fix`) | Implemented (`ERROR_SEMANTICS.md`) | Verbatim structured diagnostic projection |
| Build graph, manifest, lockfile, CAS, tests | `nexa-build` (`Manifest`, `PackageGraph`, `Lockfile`, `Cas`, `System`) | Implemented (Phase 06 path deps; registry returns `E0825`) | Project discovery, target selection, check/build/test execution |
| Preview & Studio surfaces | `nexa-preview` (`PreviewArtifact`, `Provenance`, `StudioBundle`) | Implemented (Phase 10 read-only prototype) | Preview requests preserving `nexa.preview.provenance/v1` |
| Interop & adapter compatibility | `nexa-adapter`, `nexa-nidl` | Implemented (Phase 07) | Compatibility checks & adapter verification status |

### 1.3 Non-goals and strict boundaries

- **No implementation in 11A-design.** All "MUST"/"SHOULD" clauses below are normative contracts for sub-milestones 11B, 11D, and 11F.
- **No edits to frozen front-end crates** (`nexa-parser`, `nexa-sema`, `nexa-hir`) are authorized by this document.
- **No resolution of existing OPEN OQs.** In particular, `OQ-UI-22` (Studio/browser state-inspector transport and user authorization), `OQ-UI-23` (arbitrary state-type fixture encoding and per-instance selector), `OQ-PRV-02` (preview state-mutation triggers), `OQ-PRV-01` (PNG screenshot provenance/raster representation), `OQ-PRV-03` (preview hot-reload), and `OQ-PRV-04` (native preview capability defaults) remain **explicitly OPEN**.
- **No ADR-0034 Core write-gate bypass.** Read-only inspection, slicing, checking, diagnostics, preview requests, and compatibility checks are unblocked. Agent write operations (`patch/apply`) are strictly gated by [ADR-0009](../decisions/ADR-0009-agent-safety-and-auto-recovery.md), [ADR-0034](../decisions/ADR-0034-core-ownership-debt-before-semantic-editing.md), [SEMANTIC_EDITING.md](SEMANTIC_EDITING.md), and [RECOVERY_ENGINE.md](../compiler/RECOVERY_ENGINE.md).
- **No unauthenticated TCP listener.** The Agent API MUST NOT bind `0.0.0.0` or any unauthenticated TCP socket (`SECURITY_MODEL.md §4`).

---

## 2. Transport, framing, and security boundary

### 2.1 Transport protocol

1. **Primary transport (`[Decided]`, ADR-0009, ADR-0041):** JSON-RPC 2.0 over `stdio` launched explicitly via `nexa agent serve [--root <dir>] [--allow-writes] [--offline]`. One request/response or notification per line (JSON Lines / NDJSON over stdin/stdout; human-readable logs on stderr only).
2. **Optional future local IPC transport:** User-private Unix domain socket (`0600` permissions, same-UID only) MAY be added in a later sub-milestone for shared LSP/Agent query hosting (`BUILD_ARCHITECTURE.md §7`), and MUST NOT be enabled by default.
3. **No unauthenticated network TCP.** Any remote or browser-facing transport is out of scope for v1.
4. **Deterministic serialization:** All JSON object keys emitted by Nexa MUST be sorted lexicographically (matching `nexa-diag` and `nexa-preview` canonical JSON practice). Arrays whose order is semantic (items, spans, diagnostics, dependencies) MUST preserve deterministic source/lexical order.

### 2.2 Input validation and resource ceilings (Threat T7)

All incoming JSON-RPC payloads are untrusted (`SECURITY_MODEL.md §2`). The Agent API server MUST enforce hard ceilings before dispatching any operation:

| Limit | Default v1 ceiling | Violation behavior |
|---|---|---|
| Max single request line | `1 MiB` (1,048,576 bytes) | Reject with `nexa.agent.error/v1` code `AGT_PAYLOAD_TOO_LARGE` |
| Max JSON nesting depth | `64` | Reject with `AGT_INVALID_REQUEST` |
| Duplicate JSON object keys | Forbidden (reject) | Reject with `AGT_INVALID_REQUEST` |
| Invalid UTF-8 / BOM | Forbidden | Reject with `AGT_INVALID_REQUEST` |
| Request concurrency | Sequential per session in v1 (or bounded snapshot cancellation if concurrent in future) | Never races on workspace files |
| Max response payload (`max_bytes`) | Caller-specified up to hard cap `4 MiB` (4,194,304 bytes); default `256 KiB` for query methods | Truncate cleanly with `truncated: true` and continuation metadata (§5.2) |
| Filesystem root containment | All paths MUST resolve canonically inside workspace root (or explicitly granted dependency roots) | Reject with `AGT_PATH_ESCAPE` (symlink escapes rejected) |

### 2.3 Secret redaction (Threat T6)

1. Any source slice, diagnostic message, build log, or environment context returned by the Agent API MUST redact known secret-bearing files (`.env`, `.env.*`, `*.pem`, `*.key`, `.git/config`, `.git-credentials`, `.netrc`) and `Secret<T>` literals or values as `"[REDACTED]"`.
2. Environment variables are NEVER returned unless explicitly allowlisted in `nexa.toml` and non-secret; build/run/preview commands receive a clean minimal environment.
3. Audit logs emitted by agent write operations MUST NEVER record raw secret values.

### 2.4 Write capability gating and session modes

1. **Default mode (`read_only`, `--allow-writes` omitted):** All read-only methods succeed; any mutating method (`patch/apply`, `patch/rollback`) fails deterministically with `AGT_WRITES_DISABLED` (JSON-RPC error code `-32003`). This aligns with `ADR-0034` and `STUDIO.md`'s read-first discipline.
2. **Write-enabled mode (`--allow-writes`):** Enables `patch/preview` and gates `patch/apply` according to the T0–T3 repair policy (`ADR-0009`), pre-image SHA-256 verification, and ADR-0034 Core ownership rules (§6.2). Tier 3 edits and unapproved Tier 2 edits MUST ALWAYS fail regardless of `--allow-writes`.
3. **Preview mutation:** `preview/request` executes read-only preview evaluation only. It MUST NOT expose live UI state mutation triggers (`OQ-PRV-02` remains OPEN).

---

## 3. Versioned envelope, capabilities, and error contract

### 3.1 Versioned response envelope (`nexa.agent.envelope/v1`)

Every JSON-RPC 2.0 result MUST carry a versioned envelope with explicit `schema` identifier (`nexa.agent.<kind>/v1`) so clients can validate schema major version and inspect compiler/snapshot identity:

```json
{
  "schema": "nexa.agent.<kind>/v1",
  "compiler_version": "0.1.0",
  "workspace_root": ".",
  "snapshot": {
    "workspace_digest": "sha256:<hex>",
    "input_fingerprint": "sha256:<hex>"
  },
  "truncated": false,
  "next_cursor": null,
  "data": {}
}
```

Normative rules:

- **Schema naming:** Every payload carries `"schema": "nexa.<domain>.<kind>/v1"`.
- **Versioning policy (`COMPATIBILITY_STRATEGY.md §1 Axis 6`):**
  - Additive optional fields MAY be introduced in `v1` minor revisions; consumers MUST ignore unknown fields within the same major version `v1`.
  - Removing or renaming fields, changing field types, or changing stable diagnostic/error codes REQUIRES incrementing the schema major version (`/v2`).
  - Server rejects requests whose declared `accept_schema_major` does not include `1` with `AGT_SCHEMA_UNSUPPORTED`.
- **Spans (`SOURCE_SPANS.md`):** Every source location in every response MUST carry:
  - `path`: workspace-relative POSIX-style path (deterministic across platforms).
  - `file_id`: opaque session `u32` identifier matching `nexa_source::FileId`.
  - `start_byte`, `end_byte`: authoritative half-open UTF-8 byte offsets `[start_byte, end_byte)`.
  - `line`, `column`, `end_line`, `end_column`: 1-based display projection (columns count Unicode scalar values, never byte or terminal cells).
- **Stable symbol identity:** Every symbol returned MUST carry a deterministic `symbol_id` (canonical qualified name + declaration path + byte span anchor, e.g., `sym:<module_path>::<name>@<path>:<start_byte>`) stable across edits to unrelated files or earlier lines when addressed via symbol query, plus explicit `qualified_name`, `kind`, and `span`.

### 3.2 Capability negotiation (`agent/capabilities` → `nexa.agent.capabilities/v1`)

Before invoking methods, a client calls `agent/capabilities`:

```json
{
  "schema": "nexa.agent.capabilities/v1",
  "protocol_version": 1,
  "compiler_version": "0.1.0",
  "session_mode": "read_only",
  "transports": ["stdio"],
  "methods": [
    "agent/capabilities",
    "project/discover",
    "project/symbols",
    "symbol/summary",
    "symbol/inspect",
    "type/inspect",
    "deps/graph",
    "deps/slice",
    "diag/check",
    "diag/summary",
    "source/range",
    "symbols/changed",
    "build/incremental",
    "test/run",
    "preview/request",
    "edit/refactor",
    "patch/preview",
    "patch/apply",
    "patch/rollback",
    "compat/check"
  ],
  "write_policy": {
    "writes_enabled": false,
    "max_auto_tier": "T1",
    "t2_requires_explicit_approval": true,
    "t3_always_blocked": true,
    "adr0034_core_write_gate": "enforced"
  },
  "limits": {
    "max_request_bytes": 1048576,
    "default_response_bytes": 262144,
    "max_response_bytes": 4194304,
    "max_json_depth": 64
  },
  "open_boundaries": [
    "OQ-UI-22",
    "OQ-UI-23",
    "OQ-PRV-01",
    "OQ-PRV-02",
    "OQ-PRV-03",
    "OQ-PRV-04"
  ]
}
```

### 3.3 Structured error envelope (`nexa.agent.error/v1`)

JSON-RPC protocol errors use standard JSON-RPC codes (`-32700` parse error, `-32600` invalid request, `-32601` method not found, `-32602` invalid params). Application-level errors use server error codes `-32000..-32099` with structured `data` matching `nexa.agent.error/v1`:

```json
{
  "schema": "nexa.agent.error/v1",
  "code": "AGT_WRITES_DISABLED",
  "message": "Write operations require `--allow-writes` and an approved patch plan.",
  "details": {
    "requested_method": "patch/apply",
    "tier": "T1",
    "recovery_hint": "Start `nexa agent serve --allow-writes` or use `patch/preview`."
  },
  "diagnostics": []
}
```

| Stable error code | JSON-RPC code | Meaning |
|---|---|---|
| `AGT_INVALID_REQUEST` | `-32600` / `-32602` | Schema violation, depth exceeded, duplicate key, bad cursor |
| `AGT_PAYLOAD_TOO_LARGE` | `-32001` | Request or untruncated output exceeds hard ceiling |
| `AGT_PATH_ESCAPE` | `-32002` | Path or symlink resolves outside workspace root |
| `AGT_WRITES_DISABLED` | `-32003` | Mutating call rejected in `read_only` session |
| `AGT_SCHEMA_UNSUPPORTED` | `-32004` | Requested schema major version unsupported |
| `AGT_SYMBOL_NOT_FOUND` | `-32005` | Symbol identifier or qualified name not found |
| `AGT_CORE_WRITE_GATED` | `-32006` | Edit touches an ADR-0034 Core ownership fence or unsupported frozen-stage construct |
| `AGT_APPROVAL_REQUIRED` | `-32007` | Tier 2 patch attempted `apply` without explicit user approval token |
| `AGT_TIER3_BLOCKED` | `-32008` | Tier 3 behavior-sensitive edit hard-blocked by ADR-0009 |
| `AGT_PREIMAGE_MISMATCH` | `-32009` | Target file SHA-256 changed since patch plan/preview |
| `AGT_SECRET_REDACTED` | `-32010` | Requested target file is on the secret-redaction denylist |
| `AGT_UNSUPPORTED_CAPABILITY` | `-32011` | Requested optional capability (e.g., preview mode/flag) is not supported in this build |
| `AGT_BUILD_FAILED` | `-32012` | Check/build/test failed; structured `diagnostics` included in `data.diagnostics` |

---

## 4. Workstream 1: Structured Agent API operations

All 12 required interfaces from Master Prompt Phase 11 Workstream 1 are defined normatively below. Every method supports optional `budget: { max_bytes?, max_items? }` and returns a `nexa.agent.envelope/v1`.

### 4.1 Project discovery (`project/discover` → `nexa.agent.project/v1`)

Discovers package or workspace layout using `nexa-build::manifest::find_manifest` / `parse_manifest` and `resolve_graph`.

- **Params:** `{ path?: string, features?: string[], all_features?: bool, include_files?: bool (default false) }`
- **Response `data`:**
  - `mode`: `"package" | "workspace" | "single_file"`
  - `manifest_path`: workspace-relative path or `null`
  - `package`: `{ name, version, edition, surface, license, runtime_profile }`
  - `targets`: ordered array of `{ kind: "bin"|"lib", name, path }`
  - `workspace_members`: ordered array of `{ name, root, manifest_path }`
  - `features`: `{ declared: { name: string[] }, active: string[] }`
  - `dependencies`: `{ name, source_kind: "path"|"registry"|"git", path?, optional, features, status: "resolved"|"registry_unavailable" }[]`
  - `source_inventory_count`: integer (with optional bounded `files` list only when `include_files: true` and capped by `budget.max_items`)

### 4.2 Module and symbol listing (`project/symbols` → `nexa.agent.symbols/v1`)

Lists modules and symbols across a project, package, or single file using `nexa-parser` (AST outline) and `nexa-sema::SemanticModel`.

- **Params:** `{ scope_path?: string, kind_filter?: SymbolKind[], visibility?: "public"|"all", limit?: u32, cursor?: string }`
- **Response `data`:**
  - `modules`: `[{ module_path: string[], file_path: string, item_count: u32, has_parse_errors: bool }]`
  - `symbols`: `[{ symbol_id, name, qualified_name, kind, visibility, signature_brief, path, span: SpanDto, surface: "compact"|"pro" }]`
  - `total_count`: `u32` (total matching symbols before pagination/truncation)
  - `next_cursor`: opaque deterministic cursor or `null`

`SymbolKind` closed v1 enum: `function`, `method`, `struct`, `enum`, `variant`, `field`, `trait`, `impl`, `type_alias`, `const`, `module`, `extern_fn`, `component`, `component_prop`, `state_slot`.

### 4.3 Symbol lookup (`symbol/inspect` → `nexa.agent.symbol_inspect/v1`)

Resolves a symbol by exact `symbol_id`, `qualified_name`, or `(path, byte_offset)`.

- **Params:** `{ symbol_id?: string, qualified_name?: string, at?: { path: string, byte_offset: u32 }, include_body?: bool (default false), include_docs?: bool (default true) }`
- **Response `data`:**
  - `symbol_id`, `name`, `qualified_name`, `kind`, `visibility`, `surface`
  - `span`: full declaration `SpanDto` (`path`, `start_byte`, `end_byte`, `line`, `column`, `end_line`, `end_column`)
  - `signature`: canonical Pro-style signature string + structured `signature_ast` (params with `borrow|mut|take`, generics, bounds, return type, `is_async`)
  - `attributes`: declared attributes (`#[derive(...)]`, `#[repr(C)]`, `#[deprecated(...)]`, `#[test]`, `#[cfg(...)]`)
  - `doc_comment`: extracted leading comment text if `include_docs: true` (else `null`)
  - `body_excerpt`: present only when `include_body: true` and bounded by `budget.max_bytes`
  - `core_gate_flags`: array of any active ADR-0034 / Core boundary flags detected on this symbol (e.g., `state_enum_gate`, `noncopy_clone_gate`, `async_codegen_gate`, `none`)

### 4.4 Type inspection (`type/inspect` → `nexa.agent.type_inspect/v1`)

Inspects a nominal type, trait, or expression type at a source position using `nexa-sema::SemanticModel` (`defs`, `traits`, `impls`, `types`, `expr_types`, `local_types`).

- **Params:** `{ symbol_id?: string, qualified_name?: string, at?: { path: string, byte_offset: u32 }, include_impls?: bool (default true) }`
- **Response `data`:**
  - `type_repr`: canonical type string (surface-neutral Pro notation)
  - `ownership_class`: `"copy" | "owned_move" | "view_borrowed" | "opaque_handle" | "unknown"`
  - `nominal`: when struct/enum: `{ kind, def_id, generics, bounds, fields?, variants?, derive_copy, derive_clone, repr_c, span }`
  - `trait_decl`: when trait: `{ generics, bounds, methods, assoc_consts, span }`
  - `component`: when UI component: `{ props, children_index, state_slots, hooks, builtin }` (from `ComponentInfo`)
  - `implementations`: bounded list of inherent and trait `impl` blocks `{ impl_id, trait_ref?, self_ty, methods, span }`
  - `inferred_from_surface`: `"explicit" | "inferred_compact" | "expression_type"`

### 4.5 Dependency graph inspection (`deps/graph` → `nexa.agent.deps/v1`)

Projects `nexa-build::graph::PackageGraph` and internal module DAGs.

- **Params:** `{ path?: string, features?: string[], include_modules?: bool (default true) }`
- **Response `data`:**
  - `packages`: `[{ id, name, version, edition, source_kind, source_detail, sha256?, license?, features_enabled, optional, root_target: bool }]`
  - `package_edges`: `[{ from, to, kind: "path"|"registry"|"git", optional, activated_features }]`
  - `module_edges`: `[{ from_module, to_module, file_path, imports: string[] }]` (when `include_modules: true`)
  - `has_cycles`: `bool` (always `false` for valid buildable package graphs; cycle trace in `cycle_path` if detected)
  - `lockfile_status`: `{ present: bool, version?: u32, drift: bool }`

### 4.6 Diagnostics (`diag/check` → `nexa.agent.diagnostics/v1`)

Runs lex/parse/sema (or package check) and returns structured diagnostics preserving `nexa-diag` `schema_version: 1` fields verbatim.

- **Params:** `{ path?: string, single_file?: string, surface?: "compact"|"pro"|"mixed", features?: string[], changed_files?: { path: string, content: string }[] (in-memory overlay, never writes disk) }`
- **Response `data`:**
  - `schema_version`: `1` (matches `nexa-diag`)
  - `build_state`: `"COMPLETE" | "DEGRADED" | "PREVIEW_ONLY" | "FAILED"` (per [RECOVERY_ENGINE.md](../compiler/RECOVERY_ENGINE.md) Stage D)
  - `error_count`, `warning_count`, `info_count`: `u32`
  - `diagnostics`: ordered array of `nexa-diag` objects (`code`, `severity`, `stage`, `message`, `span`, `labels`, `notes`, `fixes` with `tier: T0..T3` and `auto_applicable: bool`)
  - `affected_modules`: list of modules checked vs isolated/skipped (per Stage C)

### 4.7 Incremental check/build (`build/incremental` → `nexa.agent.check_build/v1`)

Executes incremental check or native build through `nexa-build::System` with explicit cache/status reporting and NACR Stage D build state.

- **Params:** `{ operation: "check"|"build", path?: string, target?: "lib"|"bin:<name>", release?: bool (default false), features?: string[], locked?: bool, offline?: bool (default true for agent sessions unless overridden), repair?: "off"|"syntax"|"suggest" (default "off"), emit?: "bin"|"obj"|"staticlib"|"dylib" }`
- **Response `data`:**
  - `build_state`: `"COMPLETE" | "DEGRADED" | "PREVIEW_ONLY" | "FAILED"`
  - `release_eligible`: `bool` — MUST be `true` ONLY when `build_state == "COMPLETE"` and `error_count == 0` (`RECOVERY_ENGINE.md §4`)
  - `targets`: `[{ target, status: "built"|"restored"|"skipped"|"failed", artifact_path?, sha256?, artifact_kind? }]`
  - `cache_hits`, `cache_misses`: `u32`
  - `elapsed_ms`: `u64`
  - `diagnostics`: `nexa-diag` list (bounded by `budget`)
  - `audit_tx_id`: `string | null` (populated only if an approved repair transaction ran)

### 4.8 Test execution (`test/run` → `nexa.agent.test/v1`)

Compiles and executes `#[test]` functions through `nexa-build::System::build_tests` with bounded timeout and structured per-case reporting.

- **Params:** `{ path?: string, target?: "lib"|"bin:<name>", filter?: string, features?: string[], timeout_ms?: u32 (default 60000, max 600000), offline?: bool }`
- **Response `data`:**
  - `build_state`: `"COMPLETE" | "FAILED"` (tests never run on `DEGRADED` or `PREVIEW_ONLY` builds)
  - `status`: `"passed" | "failed" | "build_error" | "timeout"`
  - `passed_count`, `failed_count`, `total_count`: `u32`
  - `cases`: `[{ name, module_path, status: "ok"|"failed"|"aborted"|"not_run", duration_ms?, failure_excerpt? }]`
  - `diagnostics`: build/harness diagnostics if compilation failed

### 4.9 Preview requests (`preview/request` → `nexa.agent.preview/v1`)

Executes a deterministic, read-only preview via `nexa-preview` (`PreviewSession::compile` / `render_studio_bundle`) and preserves all `ADR-0031`..`ADR-0033` provenance labels verbatim.

- **Params:** `{ path: string, component: string, mode?: "interpreted"|"mocked"|"static-analysis", props?: object, fixture_path?: string, mocks_path?: string, events?: string[], ticks?: u64, viewport?: { width: u32, height: u32 }, device?: string, theme?: string, allow_partial?: bool (default false) }`
- **Response `data`:**
  - `provenance`: verbatim `nexa.preview.provenance/v1` object (`mode`, `badge`, `simulated_aspects`, `execution_divergences`, `fixture_inputs`, `mock_inputs`, `limits_profile`, `engine_versions`, `viewport`, `determinism_key`, `incomplete`)
  - `build_state`: `"COMPLETE" | "PREVIEW_ONLY" | "FAILED"` (when `allow_partial: true`, returns `PREVIEW_ONLY` and explicitly marks unaffected vs failed components)
  - `subset_manifest`: `nexa.preview.subset/v1`
  - `inspector`: `nexa.ui.state-inspector/v1` (read-only, redacted by default per `STATE_MODEL.md §15`; `OQ-UI-22` and `OQ-PRV-02` remain OPEN)
  - `tui_frame_excerpt`, `svg_document` (sanitized, bounded by `budget.max_bytes`)
  - `diagnostics`, `placeholders`

### 4.10 Refactoring (`edit/refactor` → `nexa.agent.patch/v1`)

Produces a structured, previewable refactoring plan (never silently mutates disk).

- **Params:** `{ operation: "rename"|"add_declaration"|"remove_declaration"|"change_type"|"update_import"|"extract_function"|"format_region", params: object, dry_run?: bool (default true) }`
- **Response `data`:** conforms to `nexa.agent.patch/v1` and `nexa.semantic_edit.plan/v1` ([SEMANTIC_EDITING.md](SEMANTIC_EDITING.md)), including pre-image SHA-256 digests, exact byte-range edits, unified diff, inverse patch, repair tier (`T1`/`T2`/`T3`), affected symbols, and ADR-0034 Core write-gate verdict (`allowed`, `approval_required`, `gated_by_core_fence`, `blocked_t3`).

### 4.11 Semantic patches (`patch/preview`, `patch/apply`, `patch/rollback` → `nexa.agent.patch/v1`)

- `patch/preview`: validates a structured patch or edit plan in memory against current file pre-images, parser, sema, comment-preservation invariants, ADR-0034 gates, and repair tier policy without modifying disk.
- `patch/apply`: applies a previously previewed/approved patch atomically via `.nexa/agent-tx/` (requires `--allow-writes`; T1 deterministic patches require `preimage_sha256` match; T2 patches require explicit user `approval_token`; T3 ALWAYS fails; Core-fenced edits fail with `AGT_CORE_WRITE_GATED`).
- `patch/rollback`: reverses a recorded `tx_id` from `.nexa/agent-tx/` after verifying current file SHA-256 equals the transaction's post-image digest (no silent overwrite of newer user edits!).

### 4.12 Compatibility checks (`compat/check` → `nexa.agent.compat/v1`)

Performs read-only language edition, manifest, lockfile, NIDL, and adapter compatibility checks ([COMPATIBILITY_STRATEGY.md](../specification/COMPATIBILITY_STRATEGY.md)).

- **Params:** `{ path?: string, target_edition?: string, target_compiler_version?: string, compare_nidl?: { old: string, new: string }, check_adapters?: bool (default true) }`
- **Response `data`:**
  - `current`: `{ compiler_version, edition, manifest_version, lockfile_version }`
  - `edition_compatible`: `bool`, `migration_diagnostics`: `[{ code, severity, message, span?, deterministic_fix_available: bool }]`
  - `lockfile_compatible`: `bool`
  - `adapters`: `[{ id, framework, framework_version, nexa_version, platforms, strategy, verification, compatible: bool, unsupported_apis: string[], semantic_differences: string[] }]`
  - `nidl_compat`: optional `{ compatible, breaking_count, changes: [...] }`

---

## 5. Workstream 2: Context-efficient operation contracts

AI agents operate under finite context windows. Dumping an entire repository when querying one symbol wastes tokens and obscures signal. The Agent API MUST provide all 7 required context-efficient operations (either as dedicated methods or compact projection modes) with **mandatory explicit byte/item budgets and deterministic truncation**.

### 5.1 Required context-efficient operations

| # | Operation | Method / Mode | Response Schema | What is returned (and excluded) |
|---|---|---|---|---|
| 1 | **Symbol summaries** | `symbol/summary` | `nexa.agent.symbol_summary/v1` | Compact one-line signature, kind, visibility, span, doc first line, and Core gate flags for a bounded batch of symbols; **omits function bodies** unless explicitly requested. |
| 2 | **File/module outlines** | `project/symbols` with `view: "outline"` | `nexa.agent.outline/v1` | Hierarchical top-level item outline (`kind`, `name`, `visibility`, `line`, `span_bytes`, `child_names` for struct/enum/trait/component); **omits expressions and statement bodies**. |
| 3 | **Dependency slices** | `deps/slice` | `nexa.agent.dep_slice/v1` | Transitive forward dependencies and/or reverse dependents of one or more target `symbol_id`s within bounded `depth` (default `2`, max `8`) and `max_symbols` (default `64`, max `512`); returns signatures + edge kinds (`calls`, `uses_type`, `imports`, `implements`, `renders_component`) without unrelated modules. |
| 4 | **Diagnostic summaries** | `diag/summary` | `nexa.agent.diagnostic_summary/v1` | Aggregated counts by `(code, severity, stage)` plus at most `max_samples_per_code` (default `2`) representative diagnostics with span and repair tier; avoids flooding context with 500 instances of one error. |
| 5 | **API signatures** | `symbol/inspect` with `view: "api"` | `nexa.agent.api_signatures/v1` | Public API surface (`pub` items only) of a module or package in canonical Pro notation (including explicit `borrow`/`mut`/`take` ownership modes, generics, trait bounds, `Result`/`Option` returns, and NIDL `extern "C"` signatures); **omits private items and all bodies**. |
| 6 | **Changed-symbol reports** | `symbols/changed` | `nexa.agent.changed_symbols/v1` | Given a baseline snapshot digest (or git revision / `.nexa/agent-tx/` `tx_id`) and current workspace, returns only added, removed, and signature/body-changed symbols with exact spans and impacted reverse dependents; **never re-returns unchanged files**. |
| 7 | **Focused source ranges** | `source/range` | `nexa.agent.source_range/v1` | Returns exact UTF-8 slice for a specific `(path, start_line, end_line)` or `(path, start_byte, end_byte)` or enclosing symbol span, with configurable `context_lines` (default `2`, max `50`), line numbers, and optional secret redaction; **never returns an entire file unless the caller explicitly asks for the full range**. |

### 5.2 Budgeting, truncation, and anti-dumping invariants

Every query method in §4 and §5 MUST obey these hard rules:

1. **No implicit full-project dumps:** `project/discover` MUST NOT enumerate every file unless `include_files: true` is explicitly passed; `symbol/inspect` MUST NOT include function bodies unless `include_body: true` is explicitly passed; `source/range` MUST require explicit bounds or a target symbol identifier.
2. **Deterministic ordering before truncation:** Items MUST be sorted deterministically (by path, byte offset, or canonical symbol ID) BEFORE applying `max_items` or `max_bytes`, so identical workspace state + identical budget yields byte-identical truncated responses.
3. **Explicit truncation disclosure:** Whenever output is clipped by `max_items` or `max_bytes`, the envelope MUST set:
   - `"truncated": true`
   - `"truncation_reason": "max_items" | "max_bytes"`
   - `"total_available": <u32>`
   - `"returned_count": <u32>`
   - `"next_cursor": "<opaque-cursor>"` (or a concrete `refinement_hint` telling the caller how to narrow the query, e.g. passing `scope_path` or `kind_filter`).
4. **Never mid-UTF-8 / mid-token truncation:** `source/range` and `symbol/inspect` MUST truncate on whole line or whole item boundaries so JSON always remains valid UTF-8 and syntactically clean.
5. **Token-efficiency guarantee (`[Decided]`, ADR-0041):** A targeted `deps/slice` or `symbol/summary` query on a single symbol in a multi-module workspace MUST return strictly bounded data proportional to the requested slice, independent of total repository size.

### 5.3 Normative schema examples

#### `nexa.agent.symbol_summary/v1`

```json
{
  "schema": "nexa.agent.symbol_summary/v1",
  "compiler_version": "0.1.0",
  "workspace_root": ".",
  "snapshot": {"workspace_digest": "sha256:0f...", "input_fingerprint": "sha256:1a..."},
  "truncated": false,
  "next_cursor": null,
  "data": {
    "symbols": [
      {
        "symbol_id": "sym:app::counter::Counter@app.nx:0",
        "qualified_name": "app::counter::Counter",
        "kind": "component",
        "visibility": "public",
        "signature_brief": "pub component Counter(borrow label: String)",
        "doc_first_line": "Interactive counter component.",
        "path": "app.nx",
        "line": 1,
        "span_bytes": [0, 420],
        "core_gate_flags": []
      }
    ],
    "returned_count": 1,
    "total_available": 1
  }
}
```

#### `nexa.agent.dep_slice/v1`

```json
{
  "schema": "nexa.agent.dep_slice/v1",
  "compiler_version": "0.1.0",
  "workspace_root": ".",
  "snapshot": {"workspace_digest": "sha256:0f...", "input_fingerprint": "sha256:1a..."},
  "truncated": false,
  "next_cursor": null,
  "data": {
    "roots": ["sym:app::checkout::submit@app.nx:512"],
    "direction": "both",
    "max_depth_reached": 2,
    "nodes": [
      {"symbol_id": "sym:app::checkout::submit@app.nx:512", "kind": "function", "signature_brief": "fn submit(borrow cart: Cart) -> Result<Receipt, Err>", "depth": 0},
      {"symbol_id": "sym:app::cart::Cart@app.nx:120", "kind": "struct", "signature_brief": "struct Cart { items: Vec<Item> }", "depth": 1}
    ],
    "edges": [
      {"from": "sym:app::checkout::submit@app.nx:512", "to": "sym:app::cart::Cart@app.nx:120", "relation": "uses_type"}
    ]
  }
}
```

#### `nexa.agent.changed_symbols/v1`

```json
{
  "schema": "nexa.agent.changed_symbols/v1",
  "compiler_version": "0.1.0",
  "workspace_root": ".",
  "snapshot": {"workspace_digest": "sha256:2b...", "input_fingerprint": "sha256:3c..."},
  "truncated": false,
  "next_cursor": null,
  "data": {
    "baseline_digest": "sha256:0f...",
    "added": [],
    "removed": [],
    "modified": [
      {
        "symbol_id": "sym:app::math::add@app.nx:18",
        "change_kind": "body_only",
        "signature_changed": false,
        "before_sha256": "sha256:aa...",
        "after_sha256": "sha256:bb...",
        "span": {"path": "app.nx", "file_id": 0, "start_byte": 18, "end_byte": 54, "line": 2, "column": 1, "end_line": 2, "end_column": 37}
      }
    ],
    "impacted_dependents": []
  }
}
```

---

## 6. Architectural gates and integration invariants

### 6.1 Crate ownership (modularity per Contract §6 & §28)

- The Agent API implementation belongs in a dedicated crate (`compiler/nexa-agent` or `tools/nexa-agent`, wired to `nexa agent serve` in `compiler/nexa`) depending ONLY on public read-only surfaces of `nexa-source`, `nexa-lexer`, `nexa-token`, `nexa-parser`, `nexa-ast`, `nexa-sema`, `nexa-diag`, `nexa-build`, `nexa-preview`, `nexa-adapter`, and `nexa-nidl`.
- Compiler core crates (`nexa-sema`, `nexa-hir`, `nexa-mir`, `nexa-codegen*`, `nxr-core`) MUST NOT take a dependency on `nexa-agent`.
- Optional plugin runtime (`nxr-plugin`, Wasmtime) MUST remain outside the default `nexa-agent` build unless explicitly enabled (Contract §6).

### 6.2 ADR-0034 Core ownership sequencing gate & frozen front-end boundary

1. **Frozen front end:** `compiler/nexa-parser`, `compiler/nexa-sema`, and `compiler/nexa-hir` MUST NOT be modified to implement Agent API queries. All read-only schemas in §4.1–§4.9 and §5.1 project existing `Program` and `SemanticModel` public structs.
2. **Read-only unblocked vs write gated:**
   - Sub-milestone **11B** implements read-only Agent API + context-efficient queries without requiring any Core debt work.
   - Agent write operations (`patch/apply`) MUST enforce the `ADR-0034` Core ownership boundaries documented in [CORE_DEBT_PLAN.md](../compiler/CORE_DEBT_PLAN.md) and [KNOWN_LIMITATIONS.md](../release/KNOWN_LIMITATIONS.md):
     - T0 in-memory diagnostics/slices are unblocked.
     - T1 mechanical deterministic syntax/import/format edits that preserve comments and do not alter Core ownership semantics are opt-in (`--allow-writes` + `--repair=syntax`) and reversible via `.nexa/agent-tx/`.
     - T2 semantic edits touching ownership, borrowing, async codegen (`E0601`/`E0801`), `E0603` worker capture, non-Copy `State` gates (`E0920`), partial moves, or `unsafe`/FFI require explicit user approval AND MUST fail closed (`AGT_CORE_WRITE_GATED`) whenever the touched construct crosses a retained Core fence.
     - T3 edits (auth, authorization, crypto, payments, persistence, concurrency, ownership/unsafe/FFI semantics) are ALWAYS hard-blocked (`AGT_TIER3_BLOCKED`).

### 6.3 Preserved OPEN questions & newly recorded OPEN questions

**Preserved OPEN (NOT resolved in 11A-design):**

- `OQ-UI-22` (`STATE_MODEL.md §15/§19`, `PREVIEW_ARCHITECTURE.md §8`): *"Which transport exposes the logical state inspector, and how is user authorization represented?"* — This document defines the Agent API's own local `stdio` transport and session `--allow-writes` gate, and consumes the read-only `nexa.ui.state-inspector/v1` wire shape inside `preview/request`. It does **NOT** resolve `OQ-UI-22` for Studio's browser/server inspector transport or general state-inspector authorization representation.
- `OQ-UI-23` (arbitrary state-type fixture encoding & per-instance selector): `preview/request` v1 continues to accept only the existing JSON-compatible fixture subset and reports `NotFixtureable` for unsupported types.
- `OQ-PRV-01`, `OQ-PRV-02`, `OQ-PRV-03`, `OQ-PRV-04`: PNG provenance/raster policy, preview state-mutation triggers, preview hot-reload semantics, and native preview default grants remain explicitly OPEN.

**New OPEN questions surfaced by this design (recorded, not resolved here):**

| ID | Exact question | Constraints in this design | Owner / when |
|---|---|---|---|
| **OQ-AGT-01** | Should interactive long-lived `nexa-agent` / `nexa-lsp` sessions share a single warm in-memory `nexa-query` database over a user-private `0600` Unix domain socket, or remain independent stdio child processes in v1? | v1 ships strictly stdio JSON-RPC 2.0 with no socket and no daemon (`ADR-0010`, `ADR-0041`). | Phase 11F/LSP+Agent integration benchmark (if cold reload > 150 ms on large workspaces) |
| **OQ-AGT-02** | What deterministic syntax for `symbol_id` remains maximally stable across insertions earlier in the same file (content-hash fingerprint vs structural path + span)? | v1 specifies canonical qualified name + path + span anchor (`sym:<mod>::<name>@<path>:<start_byte>`) plus explicit `qualified_name` lookup so edits outside a declaration never break symbol queries. | Phase 11B implementation & fuzz testing |
| **OQ-AGT-03** | How should in-memory unsaved editor buffers (`changed_files` overlay in `diag/check`) interact with on-disk `.nexa/agent-tx/` pre-image SHA-256 digests during `patch/preview` and `patch/apply`? | v1 requires `patch/preview` and `patch/apply` to verify explicit `preimage_sha256` against either the supplied buffer digest or disk content; silent disk overwrite of dirty buffers is forbidden. | Phase 11D/11F (LSP + Agent buffer sync design) |

> **12B wording reconciliation (2026-12-25):** the Phase 11A plan table
> phrases `OQ-AGT-02` around stable *symbol identity policy* and
> `OQ-AGT-03` around *unsaved-buffer/pre-image interaction*; the rows above
> phrase the same open questions as `symbol_id` syntax stability and
> overlay-vs-pre-image verification. Both wordings are preserved here as
> the same OPEN questions; no protocol change is made in 12B (see
> `docs/release/CLAIM_MATRIX.md`).

---

## 7. Acceptance criteria for Phase 11B / 11D implementation

1. **Schema conformance:** Every method returns valid JSON matching its `nexa.agent.*/v1` schema with deterministic sorted keys and exact `SpanDto` UTF-8 byte offsets.
2. **Context-budget enforcement:** Golden tests verify `max_bytes` / `max_items` truncation sets `truncated: true`, `next_cursor`, and never dumps unrelated files on targeted symbol queries.
3. **Security boundary:** Negative tests verify rejection of oversized payloads, deep JSON (>64), duplicate keys, path traversal / symlink escape, secret-file read requests, and mutating calls in `read_only` mode.
4. **ADR-0034 & ADR-0009 enforcement:** Negative tests verify T2 without approval fails (`AGT_APPROVAL_REQUIRED`), T3 always fails (`AGT_TIER3_BLOCKED`), and Core-fenced edits fail (`AGT_CORE_WRITE_GATED`).
5. **Zero regression:** Existing 1,067 tests (Rust 1.97.0) and 1,135 tests incl. doctests (Rust 1.100.1) remain passing with frozen `nexa-parser`, `nexa-sema`, and `nexa-hir` untouched.

---

## 8. Phase 11B Implementation Status & Operational Contract

Implemented in `compiler/nexa-agent` (local workspace crates only, zero external crates.io dependencies) and wired to `nexa agent serve` in `compiler/nexa`:

- **CLI entry point:** `nexa agent serve [--root <dir>] [--allow-writes] [--offline]`
  - Speaks strict RFC 8259 JSON-RPC 2.0 NDJSON over `stdin`/`stdout` (1 MiB max line, max JSON depth 64, duplicate key / BOM / invalid UTF-8 / batch array rejection).
  - Logs exclusively to `stderr`; never binds a TCP socket; exits `0` on EOF, `2` on invalid CLI usage or unreadable `--root`.
  - Environment variables cannot widen workspace boundaries or enable writes.
- **17 implemented read-only methods (`session_mode: "read_only"`):**
  `agent/capabilities`, `project/discover`, `project/symbols` (list + `view: "outline"`), `symbol/summary`, `symbol/inspect` (`inspect` + `view: "api"`), `symbols/api_view`, `type/inspect`, `source/range`, `deps/graph`, `deps/slice`, `symbols/changed`, `compat/check`, `diag/check`, `diag/summary`, `build/incremental`, `test/run`, `preview/request`.
- **Write-gate enforcement in 11B:**
  - Default `read_only` session: `edit/refactor`, `patch/preview`, `patch/apply`, `patch/rollback` fail deterministically with `AGT_WRITES_DISABLED` (`-32003`) and zero disk mutations.
  - `--allow-writes` requested in 11B: mutating calls fail closed with `AGT_UNSUPPORTED_CAPABILITY` (`-32011`) until Phase 11C/11D audited patch transactions land.
  - `build/incremental` with `repair: "syntax"` also fails with `AGT_WRITES_DISABLED` (`-32003`).
- **Disk-clean execution & preview honesty:**
  - `build/incremental` and `test/run` run strictly in isolated temporary mirrors with `locked: true, offline: true, no_cache: true`, never creating `target/` or modifying `nexa.lock` in the workspace; `release_eligible` is `true` only on `COMPLETE` + `0` errors; tests never execute on `DEGRADED`/`FAILED` builds.
  - `preview/request` executes read-only `nexa-preview` evaluation + `svg::render_svg` + `web::sanitize_svg`, preserves `nexa.preview.provenance/v1`, mandatory `SIMULATED PREVIEW` / `STATIC ANALYSIS` badges, and read-only redacted `nexa.ui.state-inspector/v1`, and keeps `OQ-UI-22`, `OQ-UI-23`, and `OQ-PRV-01..04` explicitly OPEN.

---

## 9. Phase 11D Write-Gated Agent API & NACR Integration (2026-12-25)

Phase 11D completes all 21 Agent API methods and 24 versioned schemas (`compiler/nexa-agent` wired to `compiler/nexa-edit` and `compiler/nexa-recovery`):

- **Session modes & `agent/capabilities`:**
  - Default (`read_only`, `--allow-writes` omitted): `session_mode: "read_only"`, `methods` lists the 17 read-only methods, `write_policy.writes_enabled: false`. Calling `edit/refactor`, `patch/preview`, `patch/apply`, `patch/rollback`, or `build/incremental(repair: "syntax")` fails deterministically with `AGT_WRITES_DISABLED` (`-32003`) and zero disk writes; `build/incremental(repair: "suggest")` and `preview/request(allow_partial: true)` succeed read-only.
  - Write-enabled (`write_enabled`, `--allow-writes` passed): `session_mode: "write_enabled"`, `methods` lists all 21 methods (sorted lexicographically), `deferred_methods: []`, `write_methods: ["edit/refactor", "patch/apply", "patch/preview", "patch/rollback"]`, `write_policy: { writes_enabled: true, max_auto_tier: "T1", t2_requires_explicit_approval: true, t3_always_blocked: true, adr0034_core_write_gate: "enforced", core_writes: "gated", tier3_semantic_edits: "blocked" }`.
  - Note on `protocol_version`: continues to return string `"2.0"` per Phase 11B wire contract while every payload carries its versioned `schema: "nexa.*/v1"` identifier (`OQ-AGT-03` additive v1 policy).
- **4 write/refactor/patch methods (`compiler/nexa-agent/src/write_ops.rs`):**
  - `edit/refactor` → `nexa.agent.patch/v1` (`mode: "refactor_preview"`, `applied: false`, zero disk writes): accepts all 7 operations (`add_declaration`, `remove_declaration`, `update_import`, `format_region`, `rename` / `rename_symbol`, `change_type`, `extract_function`) across Compact and Pro surfaces, plus explicit `symbol_id` resolution across workspace files.
  - `patch/preview` → `nexa.agent.patch/v1` (`mode: "patch_preview"`, `applied: false`, zero disk writes): supports semantic operation plans, explicit `changed_files` overlay diffs, structured `applied_edits` with `preimage_sha256` + `authorized_comment_removals`, or serialized `nexa.semantic_edit.plan/v1` JSON; validates pre-images, UTF-8 boundaries, comment conservation, `draft_preview_only`, ADR-0009 T0–T3 tier, and ADR-0034 Core fences.
  - `patch/apply` → `nexa.agent.patch/v1` (`mode: "patch_apply"`, `applied: true`, `tx_id: "tx-..."`): enforces `--allow-writes` (`-32003`), path containment (`AGT_PATH_ESCAPE`, `-32002`), secret denylist (`AGT_SECRET_REDACTED`, `-32010`), pre-image SHA-256 (`AGT_PREIMAGE_MISMATCH`, `-32009`), ADR-0034 Core fence (`AGT_CORE_WRITE_GATED`, `-32006`), T2 explicit `approved: true` / `approval_token` (`AGT_APPROVAL_REQUIRED`, `-32007`), and T3 hard block (`AGT_TIER3_BLOCKED`, `-32008` even with approval token); commits atomically via `.nexa/agent-tx/` (`audit.jsonl`, `index.json`, snapshots).
  - `patch/rollback` → `nexa.agent.patch/v1` (`mode: "rolled_back"`, `rollback: nexa.semantic_edit.rollback/v1`): reverses a recorded `tx_id` byte-identically; refuses manual post-apply user edits with `AGT_PREIMAGE_MISMATCH` (`-32009`) and preserves user edits untouched.
- **NACR & `symbols/changed` integration:**
  - `symbols/changed` accepts `baseline_tx_id` (`.nexa/agent-tx/` transaction snapshot) in addition to `baseline_digest` and `baseline_files`.
  - `build/incremental` supports `repair: "off" | "suggest" | "syntax"` (`off` default): `suggest` returns advisory `repair_suggestions` (`audit_tx_id: null`, disk-clean, works in both `read_only` and `write_enabled`); `syntax` applies Stage A deterministic `T1` syntax repairs atomically via `.nexa/agent-tx/` when `--allow-writes` is set (`audit_tx_id` populated, rolled back cleanly via `patch/rollback`) and fails with `AGT_WRITES_DISABLED` (`-32003`) in `read_only` mode.
- **Preserved OPEN questions:** `OQ-UI-22`, `OQ-UI-23`, `OQ-PRV-01..04`, `OQ-AGT-01..03`, `OQ-EDT-01..02`, `OQ-REC-01..02` all remain explicitly **OPEN**.
