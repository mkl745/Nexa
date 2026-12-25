# Nexa Adaptive Compilation and Recovery Engine — NACR (Phase 11 — Workstream 4, normative)

> **Document Status:** Phase 11A design (2026-12-24); NACR Stages A–E implemented in 11C/11D (safe subset; see `reports/PHASE_11_11C_REPORT.md`, `reports/PHASE_11_11D_REPORT.md`). **12B reconciliation (2026-12-25):** the original “design-only / no engine implemented” banner predated implementation and is superseded by this note; normative text below is unchanged. `OQ-REC-01/02` remain OPEN.
> **Decisions:** [ADR-0005](../decisions/ADR-0005-error-handling-model.md), [ADR-0009](../decisions/ADR-0009-agent-safety-and-auto-recovery.md), [ADR-0031](../decisions/ADR-0031-preview-trust-model-and-mandatory-mode-labelling.md), [ADR-0034](../decisions/ADR-0034-core-ownership-debt-before-semantic-editing.md), [ADR-0043](../decisions/ADR-0043-nacr-stages-partial-builds-and-repair-audit.md).
> **Related Specs:** [ERROR_SEMANTICS.md](../specification/ERROR_SEMANTICS.md), [AGENT_API.md](../tooling/AGENT_API.md), [SEMANTIC_EDITING.md](../tooling/SEMANTIC_EDITING.md), [CLI.md](../tooling/CLI.md), [PREVIEW_ARCHITECTURE.md](../tooling/PREVIEW_ARCHITECTURE.md), [SECURITY_MODEL.md](../specification/SECURITY_MODEL.md).
> **Report:** `reports/PHASE_11_11A_DESIGN_REPORT.md`.

---

## 1. Scope, normative basis, and current repository state

### 1.1 What this document defines

This document specifies **NACR (Nexa Adaptive Compilation and Recovery)**, Phase 11 Workstream 4, across all five normative stages:

- **Stage A:** Syntax recovery (§2)
- **Stage B:** Type / semantic suggestions (§3)
- **Stage C:** Failure isolation (§4)
- **Stage D:** Partial build state (`COMPLETE`, `DEGRADED`, `PREVIEW_ONLY`, `FAILED`) (§5)
- **Stage E:** Repair audit, reversible snapshots, rollback, and CLI contract (§6–§7)

### 1.2 Honest inventory of what exists in the repository today (2026-12-24)

| NACR concept | Already implemented in repo (verified) | Designed here for Phase 11 (not yet implemented) |
|---|---|---|
| Parser recovery nodes | `nexa-parser` sets `Program::recovered = true` and explicit `Error` variants (`ItemKind::Error`, `StmtKind::Error`, `ExprKind::Error`, `TypeKind::Error`, `PatternKind::Error`, `ViewNode::Error`) without panicking | Stage A lossless deterministic repair proposals (`T1`) using token leading trivia |
| Diagnostic fixes & tiers | `nexa-diag` defines `RepairTier::{T0, T1, T2, T3}` and `Fix { message, tier, start_byte, end_byte, replacement, confidence, behavior_impact }` (`schema_version: 1`) | Stage B advisory suggestions (`T2`) & policy enforcement engine |
| Preview error tolerance | `nexa-preview` sets `Mode::StaticAnalysis`, `Provenance::incomplete = true`, and error placeholders (`PREVIEW_ARCHITECTURE.md §4.4`); `nexa studio` renders an honest "Not available — NACR / recovery engine is Phase 11" slot | Stage C module/component failure isolation & `nexa preview --allow-partial` |
| Build failure behavior | `nexa-build::System` fails the target build on any error diagnostic; CAS stores only valid artifacts; no partial build state enum exists yet | Stage D closed 4-state build contract (`COMPLETE`/`DEGRADED`/`PREVIEW_ONLY`/`FAILED`) & release isolation |
| Audit & rollback | None implemented yet | Stage E `.nexa/agent-tx/` JSONL audit trail, reversible snapshots, `nexa repair rollback`, CLI flags |

### 1.3 Non-goals and hard constraints

- **No implementation in 11A-design.**
- **No edits to frozen `nexa-parser`, `nexa-sema`, or `nexa-hir`.** Where Stage A/C need richer recovery or module isolation, Phase 11C builds the recovery/isolation layer in `compiler/nexa-recovery` and `compiler/nexa-build` around the existing public parser/sema APIs. Any edit to frozen parser/sema/HIR requires a separate explicit freeze-lift ADR.
- **Zero silent mutation (§13).** Default behavior of all compiler commands MUST remain `--repair=off`. Original user source MUST ALWAYS be preserved verbatim with reversible snapshots before any disk write.
- **No production release from partial builds.** A `DEGRADED`, `PREVIEW_ONLY`, or `FAILED` build MUST NEVER produce or publish a production artifact, MUST NEVER poison the production CAS, and MUST NEVER exit `0` for `nexa build`.

---

## 2. Stage A: Syntax recovery

Stage A handles lexical and grammatical errors (`E0001`–`E0099`) deterministically over UTF-8 source.

### 2.1 Scope of Stage A repairs

1. **In-memory syntax recovery (`T0`, always available in diagnostics & preview):**
   - Missing closing delimiters (`)`, `]`, `}`, `>`) synthesized in-memory as zero-width insertion suggestions at exact UTF-8 byte spans without writing to disk (`SOURCE_SPANS.md`).
   - Invalid token sequence recovery (`E0002`) at statement/declaration boundaries (`;`, `}`, item starters) preserving independent subsequent items.
   - Compact/Pro safe formatting repairs (missing semicolon in Pro non-tail statements, malformed lexical aliases `public`/`module`/`ret` normalization suggestions, non-NFC Unicode identifier normalization per `LANGUAGE_SPEC.md §2.4`).
2. **Deterministic disk-applied syntax repair (`T1`, opt-in via `--repair=syntax`):**
   - Strict allowlist of mechanically deterministic syntax fixes with `confidence >= 0.95` and zero ambiguity about programmer intent:
     - Unclosed `)`, `]`, `}` at EOF or matching enclosing block end.
     - Missing `;` on a Pro-surface statement followed by a newline and a clear statement/declaration starter.
     - Misspelled keyword alias or safe delimiter typo (e.g., `=>` vs `=` only when syntactically unambiguous in a `match` arm; NEVER guess expression semantics!).
     - Safe whitespace/indentation formatting repair around the repaired token while preserving 100% of comments (`SEMANTIC_EDITING.md §2`).
   - **Hard rules:**
     - MUST NOT alter string/char/byte literal contents.
     - MUST NOT delete code tokens except explicitly invalid garbage tokens inside a diagnosed `E0002` recovery span when approved under `--repair=syntax`.
     - MUST NEVER silently alter authentication, authorization, cryptography, payments, persistence, concurrency, `unsafe`, or FFI code (`§13`).
     - Every applied `T1` disk edit MUST first persist a reversible snapshot in `.nexa/agent-tx/` (Stage E) and verify pre-image SHA-256.

---

## 3. Stage B: Type and semantic suggestions

Stage B handles semantic diagnostics (`E0101`–`E0799`, `E1010`–`E1018`).

### 3.1 Scope of Stage B suggestions

1. **Likely type mismatch fix (`E0201`):** e.g., explicit integer literal suffix adjustment (`0` → `0i64`) when target type is unambiguous, or missing `?` propagation when enclosing return type is compatible `Result`/`Option` — emitted ONLY as an advisory suggestion (`T2`), NEVER auto-applied.
2. **Missing import suggestion (`E0101`):** searches `SemanticModel::symbols` across workspace modules for unique unambiguous public symbol matches (Levenshtein distance bounded + exact match in imported/re-exported modules). Exact unambiguous in-package import MAY be offered as `T1` suggestion when the symbol exists in exactly one accessible module; ambiguous or cross-package imports are strictly `T2` suggestions requiring explicit user approval.
3. **Invalid argument suggestion:** parameter count or ownership-mode hint (`borrow`/`mut`/`take`) derived from `SemanticModel::signatures`.
4. **Trait / constraint guidance (`E0210`, `E0220`):** structured explanation of missing trait impl, ambiguous impl candidates, or missing `match` enum variants (listing exact variant names).

### 3.2 Strict approval and blocking rules (ADR-0009, §13)

- **Never auto-apply uncertain semantic changes (`[Decided]`).** Any suggestion whose intent is not mechanically deterministic (`confidence < 0.95` or semantic effect beyond syntax/import) MUST be classified **`T2`** and returned as a structured proposal ONLY.
- **Apply ONLY with explicit user approval** (interactive confirmation, CLI `nexa repair apply --tx <id> --approve`, or Agent API `patch/apply` with explicit user `approval_token`).
- **Hard-blocked Tier 3 (`T3`, `auto_applicable: false`, `apply_blocked: true`):** Any edit touching authentication, authorization, cryptography, payments, persistence, concurrency, `unsafe` blocks, FFI/NIDL boundaries, or ownership/lifetime semantics (`E0401`–`E0421`, `E0501`–`E0503`, `E0601`–`E0603`, `E0920`) MUST NEVER be auto-applied AND MUST be refused by automated apply paths (`AGT_TIER3_BLOCKED`).

---

## 4. Stage C: Failure isolation

Stage C prevents a failure in one independent module, package, or component from blinding the developer or agent to unrelated valid code.

### 4.1 Isolation model

1. **Unit of isolation:** Analysis distinguishes three isolation boundaries in strict DAG order:
   - **Workspace / Package DAG (`nexa-build::PackageGraph`):** Independent packages in a workspace whose dependency subgraph contains no failed package MAY continue checking and building.
   - **Module DAG (intra-package `SourceUnit` graph):** Within a package, independent modules with no broken type/symbol dependency edge to a failed module MAY complete syntax and semantic checks when operating in isolated check/preview mode (`check --keep-going` / `preview --allow-partial`).
   - **Component isolation (`nexa-preview`):** Within a UI source unit, a component whose transitive call/type dependency closure is error-free MAY be previewed even when a sibling unrelated component has a compile error, ONLY when invoked with `--allow-partial` AND strictly labeled `PREVIEW_ONLY` with `incomplete: true` (`ADR-0031`).
2. **Preserving failed-module diagnostics (mandatory):**
   - Failure isolation MUST NEVER suppress, hide, or discard diagnostics from failed modules.
   - Every isolated/skipped module or component MUST appear explicitly in the structured report (`skipped_due_to: [failed_module_or_symbol_ids]`) so agents and developers know the exact blast radius.
3. **Safety boundary (no cascading false soundness):**
   - If a failed module exported a `pub` symbol imported by module `B`, module `B` depends on the failed module and MUST NOT be reported as verified `COMPLETE`; `B` is marked `degraded` or `skipped_due_to_failed_dependency` with its diagnostic chain preserved.
   - Production `nexa build` (without `--allow-partial`) NEVER emits partial production binaries.

---

## 5. Stage D: Partial build state

Stage D defines a **closed 4-state enum** (`nexa.nacr.build_state/v1`) required by Master Prompt Phase 11 Workstream 4:

```text
BuildState ::= "COMPLETE" | "DEGRADED" | "PREVIEW_ONLY" | "FAILED"
```

### 5.1 Normative state definitions and emission matrix

| State | Trigger condition | Production artifact emitted? | Production CAS written? | Permitted outputs | CLI `nexa build` exit code |
|---|---|---|---|---|---|
| **`COMPLETE`** | Zero errors across all required targets/modules; zero unapplied required repairs; verified MIR & codegen complete | **YES** (only state permitted!) | **YES** | Production bin/lib/obj, release metadata, cache entry | `0` |
| **`DEGRADED`** | One or more modules/targets failed (or unresolved errors remain), while independent modules/targets completed check/analysis; produced only under explicit `--keep-going` or `--repair=suggest` analysis mode | **NO (FORBIDDEN)** | **NO (FORBIDDEN)** | Structured diagnostics + isolated per-module check reports in `.nexa/partial/` (marked `"release_eligible": false`) | `1` (always non-zero for build/check with errors) |
| **`PREVIEW_ONLY`** | Source contains syntax/semantic errors in unaffected components or required non-fatal Stage A recovery, and caller explicitly passed `nexa preview --allow-partial` | **NO (FORBIDDEN)** | **NO (FORBIDDEN)** | Preview artifact carrying `BuildState::PreviewOnly`, `provenance.incomplete = true`, `badge` retaining `STATIC ANALYSIS` / `SIMULATED PREVIEW`, and explicit list of failed/excluded components | `0` for `nexa preview --allow-partial` ONLY if root preview tree succeeded with labeled partial provenance; `1` if root cannot be previewed (`CLI.md` preview rules) |
| **`FAILED`** | Fatal manifest/build-graph error (`E0802`–`E0822`), cycle (`E0120`), codegen/link failure (`E0920`/`E0921`), or root syntax/semantic failure with no usable output | **NO (FORBIDDEN)** | **NO (FORBIDDEN)** | Structured diagnostics (`nexa-diag` / build errors) | `1` (or `2` usage/IO, `126` exec) |

### 5.2 Anti-misrepresentation invariants (hard requirements)

1. **Only `COMPLETE` may be released:** `release_eligible` MUST be `true` **if and only if** `build_state == "COMPLETE"`. Any release, packaging, publishing, or production-artifact command MUST fail deterministically on `DEGRADED`, `PREVIEW_ONLY`, or `FAILED`.
2. **CAS isolation:** Partial outputs MUST NEVER be written into the production `nexa-build::cas` cache (`~/.cache/nexa/cas/`). If persisted on disk for inspection, partial metadata MUST be written strictly under `.nexa/partial/` with explicit `"build_state"` and `"release_eligible": false` headers, and `nexa clean` MUST clean `.nexa/partial/` without touching source files.
3. **Artifact metadata tagging:** Any `.nexa/partial/manifest.json` MUST carry `"schema": "nexa.nacr.build_state/v1"`, `"build_state"`, `"release_eligible": false`, and `"diagnostic_summary"`.

---

## 6. Stage E: Repair audit, reversible snapshots, and rollback

Every proposed or applied NACR repair MUST be auditable and byte-reversibly undoable (Contract §13, ADR-0009).

### 6.1 Storage layout (workspace-local, git-ignored by default unless user commits)

```text
.nexa/
  agent-tx/
    snapshots/
      <sha256>.snap            # Immutable original UTF-8 bytes (content-addressed)
    audit.jsonl                # Append-only JSONL log (one nexa.nacr.audit/v1 object per event)
    index.json                 # Deterministic index of transactions by tx_id
  partial/                     # Isolated DEGRADED / PREVIEW_ONLY reports (never production)
```

- `.nexa/agent-tx/` writes MUST use temp-file + atomic rename (`rename`) so crashes/power loss never corrupt snapshots or source files.
- Snapshot files MUST be created and fsynced (or flushed + pre-image SHA-256 verified) BEFORE modifying any workspace source file.
- Symlink paths escaping workspace root MUST be rejected (`AGT_PATH_ESCAPE`).

### 6.2 Normative audit schema (`nexa.nacr.audit/v1`)

Every repair event (proposed, applied, rejected, approved, rolled back) appends one deterministic JSON line to `.nexa/agent-tx/audit.jsonl` containing **all 10 required fields from Master Prompt Phase 11 W4 Stage E**:

```json
{
  "schema": "nexa.nacr.audit/v1",
  "tx_id": "tx-20261224-0001",
  "timestamp_epoch": 1798134400,
  "compiler_version": "0.1.0",
  "trigger": "cli:--repair=syntax",
  "stage": "A",
  "tier": "T1",
  "confidence": 1.0,
  "reason": "Insert missing closing `}` at end of function block (E0002)",
  "affected_symbols": ["sym:app::main@src/main.nx:0"],
  "changes": [
    {
      "path": "src/main.nx",
      "preimage_sha256": "sha256:11...",
      "postimage_sha256": "sha256:22...",
      "snapshot_path": ".nexa/agent-tx/snapshots/11....snap",
      "unified_diff": "--- a/src/main.nx\n+++ b/src/main.nx\n@@ -3,1 +3,2 @@\n     x + 1\n+}\n"
    }
  ],
  "diagnostics_before": [
    {"code": "E0002", "severity": "error", "stage": "parse", "start_byte": 24, "end_byte": 24}
  ],
  "diagnostics_after": [],
  "diagnostics_introduced": [],
  "tests_executed": ["app::tests::test_main"],
  "test_outcomes": {"passed": 1, "failed": 0, "skipped": 0},
  "user_approval_status": "auto_t1_opt_in",
  "inverse_operation": {
    "kind": "restore_snapshot",
    "preimage_sha256": "sha256:11...",
    "expected_current_sha256": "sha256:22..."
  },
  "rollback_state": "not_rolled_back"
}
```

### 6.3 Closed approval status enum

`user_approval_status` MUST be one of:
- `"proposal_only"` (T0 / T2 preview, nothing written to disk)
- `"auto_t1_opt_in"` (T1 deterministic syntax/mechanical repair explicitly enabled via `--repair=syntax` or approved `--allow-writes`)
- `"user_approved"` (T2 repair explicitly approved by human user or authorized caller token)
- `"rejected"` (user declined proposal)
- `"blocked_t3"` (Tier 3 behavior-sensitive edit hard-blocked)
- `"blocked_adr0034"` (blocked by Core ownership fence)

### 6.4 Rollback contract (`[Decided]`)

1. `nexa repair rollback <tx_id>` (and Agent API `patch/rollback`) looks up `tx_id` in `.nexa/agent-tx/index.json` and reads its `.snap` pre-image.
2. **Safety precondition:** Before overwriting the file on disk, rollback MUST verify that the current file's SHA-256 equals `expected_current_sha256` (the transaction's `postimage_sha256`).
   - If the user has subsequently edited the file manually, rollback MUST **refuse to clobber user edits** (`AGT_PREIMAGE_MISMATCH` / exit code `1`), print a 3-way diff hint, and change zero bytes!
3. When SHA-256 matches, rollback atomically restores the `.snap` bytes, verifies restored SHA-256 == `preimage_sha256`, and appends a new `"rollback_applied"` entry to `audit.jsonl` (audit log itself is append-only, never rewritten!).

---

## 7. CLI contract (aligned with `docs/tooling/CLI.md`)

All flags below follow the exact `docs/tooling/CLI.md` conventions (exit codes `0` success, `1` compile/check/repair failure, `2` usage/IO error, `--diagnostic-format text|json`, `--json` where specified).

### 7.1 Build, check, and preview flags

| Command / Flag | Default | Normative behavior |
|---|---|---|
| `nexa build --repair=off` | **Default** | Standard strict compilation; zero automated repairs; exit `0` ONLY on `COMPLETE`, `1` on any error. |
| `nexa build --repair=syntax` | Off | Runs Stage A deterministic `T1` syntax repairs (with Stage E snapshot + audit log) before strict compilation; **still exits `1` if remaining errors exist** (never silently turns an unfixable error into exit `0`!); emits build state in diagnostics/metadata. |
| `nexa build --repair=suggest` | Off | Runs strict build + computes Stage A/B advisory proposals (`T1`/`T2`) in structured output without modifying any file on disk; exits `1` if errors exist and `0` if `COMPLETE`. |
| `nexa check --repair=off\|syntax\|suggest` | `off` | Same repair modes for fast check without codegen. |
| `nexa check --keep-going` | Off | Stage C failure isolation across independent modules/packages; reports per-module results with `build_state: "DEGRADED"` and exits `1` whenever any module has errors. |
| `nexa preview --allow-partial` | Off | Allows previewing unaffected components when unrelated components have errors; emits `build_state: "PREVIEW_ONLY"` and `provenance.incomplete: true` (`PREVIEW_ARCHITECTURE.md §4.4`); never claims production build success. |
| `nexa repair status` | — | Lists recent transactions from `.nexa/agent-tx/index.json` and pending proposals. |
| `nexa repair diff <tx_id>` | — | Prints unified diff of transaction `<tx_id>` without modifying files. |
| `nexa repair apply <proposal_id> [--approve]` | — | Applies a previously proposed repair transaction (`T1` opt-in; `T2` requires explicit `--approve`; `T3` rejected with exit `1`). |
| `nexa repair rollback <tx_id>` | — | Pre-image SHA-256 verified atomic restore of `<tx_id>`; appends rollback record to `audit.jsonl`. |
| `nexa repair audit [--since <tx_id>] [--json]` | — | Emits `nexa.nacr.audit/v1` entries from `.nexa/agent-tx/audit.jsonl`. |

**Compatibility note with `CLI.md`:** `--repair=off|syntax|suggest` accepts exact `=` syntax and MUST reject unknown values with exit code `2` (matching `CLI.md`'s "reject invalid values, never silently coerce" rule).

---

## 8. Preserved and newly recorded OPEN questions

**Preserved OPEN (NOT resolved in 11A-design):** `OQ-PRV-02` (preview state-mutation triggers), `OQ-PRV-03` (preview hot-reload semantics), `OQ-PRV-04` (native preview default capability grants), `OQ-UI-22` (Studio inspector transport/authorization).

**New OPEN questions surfaced by this design:**

| ID | Exact question | Constraints in this design | Owner / when |
|---|---|---|---|
| **OQ-REC-01** | Should `.nexa/agent-tx/` be ignored in `.gitignore` by default (developer-local) or optionally committed in team repositories, and what is the retention/GC policy for `.snap` files? | `.snap` files are content-addressed under `.nexa/agent-tx/snapshots/`; rollback works locally regardless of git tracking; no automatic deletion of snapshots referenced by `index.json`. | Phase 11C implementation & `.gitignore` hygiene |
| **OQ-REC-02** | When Stage C isolates a broken module inside a package, how should `nexa-sema` expose per-module partial `SemanticModel` results without modifying the frozen `nexa-sema` crate? | Stage C v1 isolates at package/target boundaries via `nexa-build` and at per-file parse boundaries via `nexa-recovery` without editing frozen `nexa-sema`; intra-package partial `SemanticModel` extraction requires either a read-only facade in `nexa-recovery` or future freeze-lift approval. | Phase 11C / separate freeze-lift decision if needed |

---

## 9. Acceptance criteria for Phase 11C implementation

1. **Reversibility (100% byte-exact):** Applying a Stage A `T1` syntax repair and running `nexa repair rollback <tx_id>` restores 100% byte-identical original source (verified by SHA-256).
2. **Audit completeness:** Every applied repair writes a valid `nexa.nacr.audit/v1` record containing all 10 required Stage E fields.
3. **Uncertain semantic changes require approval:** Negative tests prove Stage B `T2` suggestions NEVER modify disk under `--repair=off`, `--repair=syntax`, or `--repair=suggest`, and fail without `--approve` / `approval_token`.
4. **Tier 3 hard-block:** Negative tests prove `T3` repairs (auth, crypto, persistence, concurrency, unsafe/FFI) are ALWAYS rejected (`blocked_t3`).
5. **Partial builds cannot be released:** Negative tests prove `DEGRADED`, `PREVIEW_ONLY`, and `FAILED` builds NEVER write production CAS entries, set `release_eligible: false`, and exit non-zero on `nexa build`.
6. **User-edit safety on rollback:** Negative test proves rollback refuses to overwrite a file modified after the repair (`AGT_PREIMAGE_MISMATCH`).
