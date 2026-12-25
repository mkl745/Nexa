# Nexa Semantic Editing Contract (Phase 11 — Workstream 3, normative)

> **Document Status:** Phase 11A design (2026-12-24) + **Phase 11D implementation delivered** (`compiler/nexa-edit`, `compiler/nexa-agent` write methods, and `--allow-writes` NACR wiring; see §9).
> **Decisions:** [ADR-0002](../decisions/ADR-0002-dual-surface-syntax-model.md), [ADR-0009](../decisions/ADR-0009-agent-safety-and-auto-recovery.md), [ADR-0034](../decisions/ADR-0034-core-ownership-debt-before-semantic-editing.md), [ADR-0042](../decisions/ADR-0042-semantic-editing-and-source-preservation.md).
> **Related Specs:** [AGENT_API.md](AGENT_API.md), [RECOVERY_ENGINE.md](../compiler/RECOVERY_ENGINE.md), [SOURCE_SPANS.md](../compiler/SOURCE_SPANS.md), [AST_SPEC.md](../compiler/AST_SPEC.md), [COMPACT_PRO_EQUIVALENCE.md](../specification/COMPACT_PRO_EQUIVALENCE.md), [LANGUAGE_SPEC.md](../specification/LANGUAGE_SPEC.md), [CLI.md](CLI.md).
> **Reports:** `reports/PHASE_11_11A_DESIGN_REPORT.md`, `reports/PHASE_11_11D_REPORT.md`.

---

## 1. Scope, current repository audit, and non-goals

### 1.1 What this document defines

This document specifies **Semantic Editing** (Phase 11 Workstream 3): AST- and symbol-level source transformation operations that preserve source mappings, comments, and user formatting beyond documented formatter behavior, validate every patch before disk write, enforce Compact/Pro surface equivalence, and respect the ADR-0034 Core ownership sequencing gate.

### 1.2 Honest audit of current repository capabilities (2026-12-24)

Designing semantic editing safely requires documenting an **existing gap in the repository** discovered during this design audit:

1. **Token trivia exists, but AST and formatter drop comments today:**
   - `compiler/nexa-token/src/lib.rs` defines `Trivia::{Whitespace(Span), LineComment(Span), BlockComment(Span)}` and attaches `leading: Vec<Trivia>` to every `Token`.
   - `compiler/nexa-lexer/src/lib.rs` lexes `//` line comments and nested `/* ... */` block comments into `Token.leading`.
   - **Gap:** `compiler/nexa-parser` builds `nexa-ast::Program` without storing comments on AST nodes, and `compiler/nexa-format/src/lib.rs` prints canonical text purely from the AST. Consequently, running `nexa fmt` today **discards all comments** and rewrites the entire file (`LANGUAGE_SPEC.md §2.5` requires: *"Formatter does not alter comments or literal contents"* and `COMPACT_PRO_EQUIVALENCE.md §4` states *"Comments and source spans are preserved where possible"*).
2. **Source spans are authoritative UTF-8 byte intervals:**
   - `compiler/nexa-source/src/lib.rs` provides `SourceMap`, `FileId`, `Span { file, start, end }` (`[start_byte, end_byte)`), and `SourceFile::line_column` (1-based line and Unicode scalar column). `SourceMap::add_file` preserves `FileId` for updated paths and recomputes line starts.
3. **No semantic refactoring engine exists yet:**
   - No rename, import update, declaration add/remove, type change, extract-function, or localized region formatter exists in the repository today.
   - `compiler/nexa-parser`, `compiler/nexa-sema`, and `compiler/nexa-hir` are **frozen**; this design MUST NOT modify those crates without separate explicit freeze-lift authorization (`ADR-0030`, `ADR-0034`).

### 1.3 Non-goals

- No implementation in 11A-design.
- No whole-file AST-reprint shortcut that silently deletes comments or reformats untouched declarations.
- No silent edits to behavior-sensitive code (`§13`): authentication, authorization, cryptography, payments, persistence, concurrency, `unsafe`/FFI, or ownership semantics.
- No bypass of `ADR-0034` Core ownership fences or `ADR-0009` T0–T3 repair policy.

---

## 2. Hard preservation invariants (Contract §13 & Master Prompt Phase 11 W3)

Every semantic editing operation MUST satisfy all seven invariants below before any byte is written to disk:

1. **Original source preservation (§13):** Every applied edit transaction MUST store a reversible snapshot (pre-image bytes or lossless inverse patch verified by SHA-256) in `.nexa/agent-tx/` prior to atomic file replacement. Rollback MUST restore byte-identical original source.
2. **UTF-8 byte-offset authority (`SOURCE_SPANS.md`):** All edit ranges `(start_byte, end_byte)` MUST be validated on valid UTF-8 code-point boundaries against the exact pre-image file bytes before slicing. Multi-byte UTF-8 identifiers and literals MUST never be split.
3. **Zero silent comment loss:** Applying any semantic edit MUST preserve **100% of unrelated comments** (file headers, doc comments `///`, line comments `//`, nested block comments `/* ... */`, and inline trailing comments `// ...`) byte-for-byte. Any operation that would relocate an adjacent comment MUST attach the comment to the moved/rewritten syntactic unit or emit an explicit diagnostic and abort — NEVER silently drop it.
4. **Minimal-diff localized editing (no collateral reformatting):** Semantic edits MUST patch ONLY the affected byte ranges (plus minimal syntactic glue such as indentation and newline separators matching surrounding style). Untouched declarations, imports, expressions, whitespace, and line endings (LF vs CRLF) elsewhere in the file MUST remain byte-identical.
5. **Explicit, documented formatting only (`LANGUAGE_SPEC.md §2.5`):** Formatting an affected region (`format_affected_region`) MUST use a trivia-preserving region formatter that preserves comments and literal contents, respects the file's active surface (`compact`, `pro`, or `mixed` local surface), and refuses to format a file or region containing parser recovery `Error` nodes (`recovered == true`).
6. **Source-mapping and line-ending preservation:** Edits MUST preserve LF/CRLF convention of the target file, maintain accurate `SourceMap` byte offsets after splice, and guarantee that re-lexing and re-parsing the resulting file yields valid non-recovered AST (unless the user explicitly invoked an incomplete draft-edit mode, which MUST NOT be persisted to disk without `--allow-partial` preview isolation).
7. **Compact/Pro surface integrity (`ADR-0002`, `COMPACT_PRO_EQUIVALENCE.md`):** Edits in a Compact file MUST emit valid Compact syntax (e.g., omitting redundant semicolons/types where idiomatic and valid, never injecting malformed Pro-only noise); edits in a Pro file MUST emit valid Pro syntax (explicit types, explicit `borrow`/`mut`/`take` modes, semicolons where required). Surface conversion MUST fail with a source-located diagnostic rather than inventing wrong types or dropping comments.

---

## 3. Trivia-aware lossless editing architecture (without editing frozen parser)

Because `compiler/nexa-parser`, `compiler/nexa-sema`, and `compiler/nexa-hir` are **frozen**, Phase 11 semantic editing adopts a **Lossless Token-Trivia Overlay** in a new crate (`compiler/nexa-edit`) rather than altering frozen `nexa-ast`:

```text
Original UTF-8 source bytes (FileId, SHA-256 pre-image)
   │
   ├──► nexa_lexer::lex(file, source)  ──► Token stream WITH leading Trivia spans
   │                                        (Whitespace, LineComment, BlockComment)
   ├──► nexa_parser::parse(file, source, surface) ──► Program (AST + NodeId + Span)
   └──► nexa_sema::analyze(...) ──► SemanticModel (SymbolTable, resolutions, types)
   │
   ▼
LosslessSourceIndex (in `nexa-edit`, read-only over lexer + parser + sema)
   • Maps every AST node span ↔ exact source byte slice
   • Associates every leading/adjacent comment Trivia span with its owning item/stmt/field
   • Records line-ending style (LF vs CRLF), indentation unit, and active surface style
   │
   ▼
SemanticEditPlanner -> validates pre-image, surface, comment attachment, ADR-0034 gates
   │
   ▼
Non-overlapping BytePatchSet (sorted descending by start_byte, non-overlapping verified)
   │
   ▼
Splice in memory -> re-lex -> re-parse -> re-analyze (nexa-sema) -> verify comment conservation
   │
   ▼
Unified Diff + Inverse Patch + SHA-256 post-image -> Stage E `.nexa/agent-tx/` atomic commit
```

**Why this satisfies the frozen-stage constraint:**
- `nexa-lexer::lex` **already** preserves `Trivia::{Whitespace, LineComment, BlockComment}` with exact byte spans on every `Token` (`compiler/nexa-token/src/lib.rs`, `compiler/nexa-lexer/src/lib.rs`).
- Building `LosslessSourceIndex` in `compiler/nexa-edit` uses only public APIs of `nexa-lexer`, `nexa-token`, `nexa-parser`, `nexa-ast`, `nexa-source`, and `nexa-sema`.
- No modification to frozen `nexa-parser`, `nexa-sema`, or `nexa-hir` is required for v1 semantic editing.
- **Honest limitation on whole-file `nexa fmt`:** Fixing `nexa fmt` itself to retain comments on whole-file AST formatting requires either migrating `nexa-format` to consume `LosslessSourceIndex` (outside frozen crates!) or adding a lossless CST layer in a future authorized change. Until `nexa-format` preserves comments, semantic editing and LSP `rangeFormatting` MUST use `nexa-edit`'s trivia-preserving region formatter rather than calling whole-file `nexa_format::format_program` on user files containing comments.

---

## 4. Normative semantic editing operations (all 7 required operations)

Each operation defines its parameters, preconditions, source/comment preservation rules, repair tier (`ADR-0009`), and ADR-0034 Core write-gate status.

### 4.1 Add / remove declaration (`add_declaration`, `remove_declaration`)

- **Parameters:**
  - `add_declaration`: `{ path, anchor: "start_of_file"|"after_imports"|"after_symbol:<id>"|"end_of_file", source_text: string, surface?: "compact"|"pro" }`
  - `remove_declaration`: `{ symbol_id: string }`
- **Preconditions:**
  - Target file MUST parse cleanly (`recovered == false`).
  - For `add_declaration`: inserted text MUST parse as one or more complete `ItemKind` declarations (no dangling expressions/syntax errors) and MUST pass name-collision checks in the target module scope (`nexa-sema`).
  - For `remove_declaration`: target MUST be a top-level or `impl`/`trait` member declaration; removing a `pub` item or an item with active callers in the workspace MUST be detected via `SemanticModel::call_resolutions` / `resolutions` and rejected or flagged `T2` with explicit dependent list.
- **Comment & formatting rules:**
  - `add_declaration` preserves all existing comments and matches surrounding blank-line spacing (one blank line between top-level items per `LANGUAGE_SPEC.md §2.5`).
  - `remove_declaration` removes ONLY the declaration's own span and its immediately attached leading doc comment / trivia (NOT unrelated preceding comments belonging to the previous item); any orphan comment between items is preserved unless explicitly confirmed.
- **Tier & ADR-0034 gate:** `T1` (deterministic, reversible) for non-`pub` unreferenced local additions/removals; `T2` (approval required) when affecting `pub` API, component slots, `#[repr(C)]`/FFI items, or items with active dependents. Hard-blocked `T3` on `unsafe` / security-sensitive declarations.

### 4.2 Rename symbol (`rename_symbol`)

- **Parameters:** `{ symbol_id: string, new_name: string, scope?: "file"|"package"|"workspace" }`
- **Preconditions:**
  - `new_name` MUST be a valid Nexa identifier (`LANGUAGE_SPEC.md §2.4`: Unicode XID, NFC-normalized, not a keyword, not `_`, no bidi control characters).
  - Target symbol MUST NOT be a builtin (`String`, `Vec`, `State`, `Column`, etc.) or an `extern "C"` / NIDL ABI symbol (`T3` hard-blocked because renaming breaks C ABI!).
  - Collision check: `new_name` MUST NOT conflict in target scope or shadow existing bindings/references in any affected file (`nexa-sema` re-check MUST introduce zero new `E0101`/`E0102` diagnostics).
- **Source-mapping & comment rules:**
  - Locates ONLY semantic reference spans (declaration identifier span + every resolved `Res::Function`/`Struct`/`Enum`/`TypeAlias`/`Const`/`Local`/`Variant`/`AssocFn`/`AssocConst` and `CallTarget` site from `SemanticModel::resolutions`, `call_resolutions`, `pattern_bindings`, `pattern_field_bindings`).
  - MUST NOT touch comments, string literals, or unrelated identifiers sharing the same spelling in different scopes!
  - Shorthand struct fields (`Point { x }`) and shorthand struct patterns (`Point { x }` in `match`) MUST expand safely to `Point { new_x: x }` (preserving local variable binding `x` if only the field is renamed!) or rename both only when the binding itself is targeted — never silently break shorthand semantics.
- **Tier & ADR-0034 gate:** `T2` (semantic edit requiring explicit user review/approval, showing exact reference list & diff). For UI component props/state slots or `State<T>` / `Handler<E>` identifiers, MUST verify against ADR-0034 Core ownership/UI gates and fail closed (`AGT_CORE_WRITE_GATED`) if the edit violates retained Core fences.

### 4.3 Change type (`change_type`)

- **Parameters:** `{ target_symbol_id: string, new_type: string }`
- **Preconditions:**
  - `new_type` MUST parse cleanly via `nexa-parser` as a valid `Type` in the target file's surface.
  - Full semantic re-check via `nexa-sema` MUST run in memory before proposing the patch; if callers/callees become ill-typed or cross an ownership/borrow boundary (`E0201`, `E0401`–`E0421`, `E0601`–`E0603`, `E0920`), the plan MUST report exact diagnostics and refuse auto-application.
- **Comment & formatting rules:** Replaces ONLY the type annotation byte span (`Type.span`) or inserts `: <new_type>` right after the identifier if omitted in Compact surface; preserves all comments and surrounding formatting.
- **Tier & ADR-0034 gate:** `T2` (always requires explicit approval; NEVER auto-applied). **Hard-blocked (`T3` / `AGT_CORE_WRITE_GATED`)** when changing FFI/`#[repr(C)]`/NIDL types, `unsafe` pointer types, concurrency/async boundaries, or any type involved in an ADR-0034 retained Core ownership fence (non-Copy `State` enum/interior-mutability, dynamic-index/user-Drop partial moves, non-Copy enum/`Box`/closure `.clone()`).

### 4.4 Update import (`update_import`)

- **Parameters:** `{ path, action: "add"|"remove"|"replace", import_path: string, alias?: string, group_item?: string, replace_with?: string }`
- **Preconditions:**
  - `import_path` MUST resolve cleanly in the module graph (`MODULE_SYSTEM.md §1`: explicit `use path::Item as Alias;`, no wildcard imports).
  - Adding an already-imported identical `DefId` MUST be a deterministic no-op (never duplicate import error).
  - Removing an import MUST verify no remaining references in the file resolve through that import.
- **Comment & formatting rules:**
  - Inserts in canonical sorted import block (preserving existing comments attached to other `use` lines and file header comments).
  - Modifying a grouped import `use m::{a, b};` preserves spacing and trailing comments inside the brace list.
- **Tier & ADR-0034 gate:** `T1` (deterministic, reversible, opt-in) for adding an unambiguous resolved import fixing `E0101` or removing a verifiably unused import; `T2` when introducing a new cross-package dependency edge (which also updates `nexa.toml` and `nexa.lock`).

### 4.5 Extract function (`extract_function`)

- **Parameters:** `{ path, range: { start_byte, end_byte }, new_fn_name: string, visibility?: "private"|"public" (default "private") }`
- **Preconditions:**
  - Selected byte range MUST map to a complete, contiguous sequence of statements (or single tail expression) inside one existing function/method body, with balanced delimiters and non-recovered AST.
  - Dataflow & ownership analysis over the selected range MUST explicitly identify:
    - `inputs`: outer locals read in the slice → become explicit parameters with exact ownership modes (`borrow`, `mut`, `take`) derived from `SemanticModel::FnAnalysis` (`moves`, `borrows`, `accesses`, `view_origins`).
    - `outputs`: outer locals written or value returned from the slice → become explicit return type (Pro) or inferred return (Compact if eligible) + destructuring binding at call site.
    - **Hard refusal conditions (ADR-0034):** MUST refuse extraction with `AGT_CORE_WRITE_GATED` if the slice contains `defer`, `return`/`break`/`continue` targeting an outer loop/function, `?` crossing incompatible error types, `.await` inside async context (`E0601`/`E0801` native async codegen limitation), `unsafe` blocks, UI `view { ... }` / `state` / `on mount` member syntax, or any ownership shape fenced by `ADR-0034` (`E0920`, non-Copy `State`, partial moves, non-Copy enum match).
- **Comment & formatting rules:** Comments inside the extracted range move with the extracted function body; comments immediately preceding/following the original statement remain at the call site; all other file comments stay byte-identical.
- **Tier & ADR-0034 gate:** `T2` (always requires explicit user review/approval; NEVER auto-applied; blocked behind ADR-0034 Core ownership verification for any ownership-sensitive extraction).

### 4.6 Apply structured patch (`apply_structured_patch`)

- **Parameters:** `nexa.semantic_edit.op/v1` containing one or more explicit `{ path, preimage_sha256, edits: [{ start_byte, end_byte, expected_old_text, new_text }] }`.
- **Validation pipeline (mandatory, ordered):**
  1. Verify `preimage_sha256` matches current file bytes on disk (or explicitly supplied buffer). Mismatch → abort (`AGT_PREIMAGE_MISMATCH`).
  2. Verify all edits are pairwise non-overlapping and sorted; verify `expected_old_text` matches the exact source slice at `[start_byte, end_byte)` byte-for-byte (guards against stale offsets).
  3. Verify every `[start_byte, end_byte)` falls on UTF-8 character boundaries.
  4. Compute comment-conservation check (`LosslessSourceIndex`): verify zero unrelated comments were deleted or corrupted.
  5. Apply splices in memory, re-lex (`nexa-lexer`), re-parse (`nexa-parser` — reject if `recovered == true` unless explicitly `draft_preview_only: true`), and re-run `nexa-sema` to capture diagnostics before vs after.
  6. Check `ADR-0009` repair tier and `ADR-0034` Core write gates (`T1` allowed opt-in; `T2` requires explicit user approval token; `T3` ALWAYS rejected).
  7. Generate unified diff, inverse patch, and post-image SHA-256; commit atomically via `.nexa/agent-tx/` ([RECOVERY_ENGINE.md](../compiler/RECOVERY_ENGINE.md) Stage E).
- **Tier & ADR-0034 gate:** Determined per patch by the highest repair tier of any affected symbol/category (`max_tier`); mixed `T1+T3` patches are rejected in full (atomic all-or-nothing).

### 4.7 Format affected region (`format_affected_region`)

- **Parameters:** `{ path, start_byte, end_byte, surface?: "compact"|"pro"|"mixed" }`
- **Preconditions:**
  - Enclosing file MUST have `recovered == false` (refuses recovered trees, matching `nexa-format::FormatError::RecoveredTree`).
  - Target range MUST cover one or more complete syntactic items/statements (never splits a token, string literal, or comment).
- **Comment & formatting rules:**
  - Uses `nexa-edit`'s trivia-preserving formatter (backed by `LosslessSourceIndex`), NOT the comment-dropping whole-file AST printer.
  - Preserves 100% of line comments and block comments inside and adjacent to the region, preserves literal spellings verbatim, matches target surface (`compact` vs `pro`) per `LANGUAGE_SPEC.md §2.5` and `COMPACT_PRO_EQUIVALENCE.md §2`.
- **Tier & ADR-0034 gate:** `T1` (mechanically deterministic, semantics-preserving, reversible).

---

## 5. Versioned schemas (`nexa.semantic_edit.op/v1` & `nexa.semantic_edit.plan/v1`)

### 5.1 Operation schema (`nexa.semantic_edit.op/v1`)

```json
{
  "schema": "nexa.semantic_edit.op/v1",
  "op_id": "op-001",
  "kind": "update_import",
  "target_path": "src/main.nx",
  "preimage_sha256": "sha256:4e...",
  "params": {
    "action": "add",
    "import_path": "app::math::add"
  },
  "surface": "compact",
  "format_affected_region": true
}
```

### 5.2 Edit plan / preview schema (`nexa.semantic_edit.plan/v1`)

```json
{
  "schema": "nexa.semantic_edit.plan/v1",
  "plan_id": "plan-20261224-0001",
  "highest_tier": "T1",
  "auto_applicable": true,
  "approval_required": false,
  "adr0034_gate_status": "allowed",
  "affected_symbols": ["sym:app::main@src/main.nx:0"],
  "file_changes": [
    {
      "path": "src/main.nx",
      "preimage_sha256": "sha256:4e...",
      "postimage_sha256": "sha256:9a...",
      "comment_count_before": 3,
      "comment_count_after": 3,
      "comments_preserved": true,
      "edits": [
        {
          "start_byte": 0,
          "end_byte": 0,
          "expected_old_text": "",
          "new_text": "use app::math::add\n",
          "reason": "Add missing import for `add` (E0101)"
        }
      ]
    }
  ],
  "unified_diff": "--- a/src/main.nx\n+++ b/src/main.nx\n@@ -1,0 +1 @@\n+use app::math::add\n",
  "diagnostics_before": ["E0101"],
  "diagnostics_after": [],
  "diagnostics_introduced": [],
  "inverse_patch_available": true
}
```

---

## 6. ADR-0034 Core ownership & security-sensitive boundary matrix

| Code / construct touched | T0 (in-memory) | T1 (deterministic opt-in) | T2 (approval required) | T3 (hard-blocked) | ADR-0034 / §13 reason |
|---|---|---|---|---|---|
| Comments, whitespace, localized formatting | Allowed | Allowed (trivia-preserving) | Allowed | N/A | Zero semantic change; preserves comments |
| Missing/unused `use` import (unambiguous local) | Allowed | Allowed | Allowed | N/A | No Core ownership change |
| Missing syntax delimiter (Stage A NACR) | Allowed | Allowed (`--repair=syntax`) | Allowed | N/A | Deterministic syntax-only, reversible |
| Rename local/private non-FFI symbol | Allowed | Preview/plan | Allowed w/ approval | N/A | Semantic references checked via `nexa-sema` |
| Rename `pub` API symbol | Allowed | Forbidden | Allowed w/ approval | N/A | Public compatibility impact (`COMPATIBILITY_STRATEGY.md`) |
| Rename `extern "C"` / NIDL / `#[repr(C)]` symbol | Allowed | Forbidden | Forbidden | **Hard-blocked** | Breaks native C ABI (`SECURITY_MODEL.md` T1) |
| Change type (ordinary compatible primitive/struct) | Allowed | Forbidden | Allowed w/ approval | N/A | May alter ownership/ABI; user review required |
| Change type touching ownership / `State` enum / partial move / async / `unsafe` | Allowed | Forbidden | **Core-gated (`AGT_CORE_WRITE_GATED`)** | **Hard-blocked** (if unsafe/FFI/concurrency) | ADR-0034 retained Core fences & §13 behavior-sensitive code |
| Extract pure synchronous function (Copy/explicit borrow inputs) | Allowed | Forbidden | Allowed w/ approval | N/A | Verified dataflow + `nexa-sema` re-check |
| Extract function touching `unsafe`, `defer`, `await`, UI `state`/`view`, or ADR-0034 fenced shapes | Allowed | Forbidden | **Core-gated (`AGT_CORE_WRITE_GATED`)** | **Hard-blocked** (unsafe/concurrency) | ADR-0034 + §13 |
| Auth / authz / crypto / payments / persistence / concurrency edits | Allowed (read) | Forbidden | Forbidden | **Hard-blocked (`AGT_TIER3_BLOCKED`)** | Contract §13 & ADR-0009 Tier 3 policy |

---

## 7. OPEN questions (recorded, not resolved here)

| ID | Exact question | Constraints in this design | Owner / when |
|---|---|---|---|
| **OQ-EDT-01** | Should `nexa fmt` itself be upgraded to consume `LosslessSourceIndex` so whole-file `nexa fmt` preserves comments, and should that require a formal `LANGUAGE_SPEC.md §2.5` implementation fix? | Semantic editing bypasses `nexa_format::format_program` and uses `nexa-edit`'s trivia-preserving region formatter so comments are never lost. | Phase 11D (can be done in `nexa-format` without touching frozen parser/sema/HIR, or coordinated with Phase 12) |
| **OQ-EDT-02** | How should `extract_function` handle functions with multiple return borrow origins (`E0411`) or view-returning closures before full ADR-0034 Core ownership debt closure completes? | Refused with `AGT_CORE_WRITE_GATED` in v1 rather than guessing lifetime elision. | Post-ADR-0034 full Core ownership closure |

---

## 8. Acceptance criteria for Phase 11D implementation

1. **Comment preservation:** Golden tests with `//`, `///`, and nested `/* /* ... */ */` comments across all 7 operations prove 100% of unrelated comments survive byte-identical.
2. **Minimal diff:** Tests verify untouched lines and LF/CRLF endings outside edited spans are byte-identical.
3. **UTF-8 byte-offset safety:** Negative tests with multi-byte Unicode identifiers (`λx`, emoji in comments/strings) prove exact boundary validation without panics or split code points.
4. **Compact/Pro parity:** Golden tests verify edits in Compact produce valid Compact and edits in Pro produce valid Pro (`COMPACT_PRO_EQUIVALENCE.md`).
5. **Reversibility & ADR-0034 gates:** Every applied edit restores 100% byte-identical original source on rollback; T2 without approval, T3 behavior-sensitive edits, and ADR-0034 Core-fenced edits are deterministically rejected.

---

## 9. Phase 11D Implementation Status & Documented Boundaries (2026-12-25)

Implemented in `compiler/nexa-edit` (`#![forbid(unsafe_code)]`, local workspace crates only, wired into `compiler/nexa-agent`):

- **All 7 semantic editing operations implemented:** `add_declaration`, `remove_declaration`, `update_import`, `format_affected_region`, `rename_symbol`, `change_type`, `extract_function`, plus multi-file `plan_structured_patch` (`apply_structured_patch`).
- **Lossless token-trivia overlay (`LosslessSourceIndex`):** Built read-only over `nexa-lexer` + `nexa-parser::parse_lexed` + `nexa-sema`. Preserves 100% of `//`, `///`, and nested `/* ... */` comments, LF/CRLF line endings, and literal contents across all operations without modifying frozen `compiler/nexa-parser`, `compiler/nexa-sema`, or `compiler/nexa-hir`.
- **ADR-0009 & ADR-0034 gates + atomic `TxStore`:** `apply_edit_plan_to_workspace` and `rollback_workspace_transaction` delegate to `nexa_recovery::TxStore` (`.nexa/agent-tx/`, `nexa.nacr.audit/v1`). `T1` deterministic edits are reversible opt-in; `T2` edits fail closed without explicit `approved: true` or non-empty `approval_token` (`AGT_APPROVAL_REQUIRED`, `-32007`); `T3` edits (FFI `extern "C"` / `#[repr(C)]`, `unsafe`, raw pointers, builtins, security-sensitive code) are always hard-blocked (`AGT_TIER3_BLOCKED`, `-32008`); edits touching `State<T>`, `Shared`, `Mutex`, `RefCell`, `LocalCell`, `Box`, ownership-sensitive modes/non-Copy types, `async`/`.await`, `defer`, control-flow jumps, UI `component` bodies, `extern` blocks, or retained Core diagnostics (`E04xx`/`E05xx`/`E0601`/`E0603`/`E0801`/`E0920`) fail closed with `AGT_CORE_WRITE_GATED` (`-32006`).
- **Documented limitations & preserved OPEN questions:**
  - `OQ-EDT-01` remains **OPEN**: whole-file `nexa fmt` (`compiler/nexa-format`) is intentionally untouched and still drops comments on full-file AST reprinting; callers requiring comment-preserving formatting MUST use `nexa-edit::format_affected_region`.
  - `OQ-EDT-02` remains **OPEN**: `extract_function` handles pure synchronous Copy/explicit-borrow slices and refuses multi-return borrow origins (`E0411`) and ownership-sensitive shapes fail-closed with `AGT_CORE_WRITE_GATED`.
  - `add_declaration` inserting `pub` items elevates to `T2` (`ADR-0009`); non-`pub` private additions are `T1`.
  - All `OQ-UI-22`, `OQ-UI-23`, `OQ-PRV-01..04`, `OQ-AGT-01..03`, `OQ-REC-01..02` remain explicitly **OPEN**.
