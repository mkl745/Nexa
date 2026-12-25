# ADR-0042: Semantic Editing Contract, Comment Preservation, and ADR-0034 Core Write Gates

- **Status:** Accepted (Phase 11A design)
- **Date:** 2026-12-24
- **Related:** ADR-0002 (dual-surface syntax), ADR-0009 (T0–T3 repair policy), ADR-0030 (narrow freeze exception), ADR-0034 (Core ownership debt before semantic editing), ADR-0041 (Agent API), ADR-0043 (NACR)
- **Supersedes:** nothing. **Governs:** `docs/tooling/SEMANTIC_EDITING.md`.

## Context

Master Prompt §13 and Phase 11 Workstream 3 require AST/symbol-level editing operations (add/remove declaration, rename symbol, change type, update import, extract function, apply structured patch, format affected region) that validate patches, preserve source mappings, and *"never silently discard comments or user formatting beyond documented formatter behavior."*

Repository audit during Phase 11A-design uncovered a concrete existing gap: while `nexa-token` (`Token.leading`) and `nexa-lexer` retain `Trivia::{Whitespace, LineComment, BlockComment}` with byte spans, `nexa-ast` does not store comments and `nexa-format::format_program` prints purely from the AST, currently discarding all comments on whole-file formatting. Meanwhile, `compiler/nexa-parser`, `compiler/nexa-sema`, and `compiler/nexa-hir` are **frozen**, and `ADR-0034` / `CORE_DEBT_PLAN.md` / `KNOWN_LIMITATIONS.md` retain explicit Core ownership fences (`E0920`, `E0601`, `E0603`, non-Copy `State`, partial moves, `unsafe`/FFI).

## Decision

1. **Lossless Token-Trivia Overlay in new crate `compiler/nexa-edit` (without editing frozen parser):** `nexa-edit` combines public outputs of `nexa-lexer` (leading `Trivia` spans for `//` and nested `/* ... */` comments), `nexa-parser` (AST + `NodeId` + `Span`), `nexa-source` (authoritative UTF-8 byte offsets), and `nexa-sema` (`SemanticModel`) into `LosslessSourceIndex`. Frozen `nexa-parser`, `nexa-sema`, and `nexa-hir` remain untouched.
2. **Localized minimal-diff edits instead of whole-file AST reprinting:** Semantic edits compute non-overlapping, UTF-8-boundary-validated `BytePatchSet`s touching ONLY the exact affected spans. Unrelated code, comments (`//`, `///`, nested `/* */`), whitespace, literal spellings, and LF/CRLF endings MUST remain byte-identical. `format_affected_region` uses `nexa-edit`'s trivia-preserving region formatter and rejects `recovered == true` trees; until `nexa-format` itself preserves comments (`OQ-EDT-01`), semantic editing and LSP formatting MUST NOT invoke whole-file `nexa_format::format_program` on user files containing comments.
3. **Mandatory pre-image SHA-256, comment-conservation verification, and reversible transactions:** Every structured patch verifies `preimage_sha256`, verifies `expected_old_text` byte-for-byte, proves 100% of unrelated comments survive, re-lexes/re-parses/re-checks in memory, and commits atomically through `.nexa/agent-tx/` with unified diff and inverse patch (Contract §13).
4. **Compact/Pro surface fidelity (`ADR-0002`):** Edits preserve the target file's surface (`compact` vs `pro`) and reject invalid surface conversions rather than guessing types or stripping comments.
5. **Strict tiering & ADR-0034 Core write-gate enforcement:**
   - `T1` (opt-in, deterministic, reversible): localized formatting, unambiguous import updates, non-`pub` unreferenced local declaration edits.
   - `T2` (explicit user approval required): rename symbol (non-FFI/non-NIDL), `change_type`, `extract_function` (pure synchronous), `pub` API changes, declaration removals with dependents.
   - `T3` (hard-blocked): auth, authorization, cryptography, payments, persistence, concurrency, `unsafe`/FFI/NIDL ABI renames or edits.
   - **ADR-0034 Core gate:** Any edit touching retained Core ownership/async/State fences (`E0920`, `E0601`, `E0801`, `E0603`, non-Copy `State` enum/interior-mutability, partial moves, non-Copy enum/`Box`/closure `.clone()`) fails closed with `AGT_CORE_WRITE_GATED`.

## Alternatives Considered

- **Edit frozen `nexa-parser` / `nexa-ast` to embed full green-tree CST nodes immediately:** Rejected for 11A/11D v1 — violates active front-end freeze and `ADR-0034` sequencing without a separate freeze-lift ADR. Revisit if green-tree CST becomes necessary for complex refactoring or whole-file `nexa fmt` (`OQ-EDT-01`).
- **Print modified AST through `nexa-format::format_program`:** Rejected — demonstrably deletes all user comments today and causes noisy collateral diffs across unrelated lines.
- **Apply regex/text find-and-replace for renames and refactors:** Rejected — unsafe across scopes, comments, string literals, and shorthand struct patterns (`SECURITY_MODEL.md` Threat T10, `ADR-0007`).

## Consequences

- **Positive:** 100% comment and formatting preservation, minimal auditable diffs, byte-exact rollback, Compact/Pro parity, zero edits to frozen parser/sema/HIR, strict compliance with §13 and ADR-0034.
- **Negative:** Some advanced cross-function ownership/view extractions (`OQ-EDT-02`) are fail-closed (`AGT_CORE_WRITE_GATED`) until full Core ownership debt closes; `nexa fmt` itself remains comment-dropping until upgraded to use trivia-aware formatting (`OQ-EDT-01`).

## Revisit Criteria

- Explicit freeze-lift ADR approved for lossless CST in `nexa-parser`/`nexa-ast` → migrate `LosslessSourceIndex` onto native CST.
- `ADR-0034` Core ownership debt items (`CORE_DEBT_PLAN.md` Steps 1–4) fully closed with sanitizer proofs → revisit `AGT_CORE_WRITE_GATED` boundaries for ownership-aware `extract_function` and `change_type`.
