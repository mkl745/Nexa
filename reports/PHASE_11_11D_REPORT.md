# Phase 11D (`11D-edit`) Implementation & Verification Report

- **Branch:** `arena/74fa198f-nexa` (PR #46 `OPEN`)
- **Base Commit:** `29287748316776dfbefb368de918b4e4abce0429` (`origin/arena/74fa198f-nexa`, exact Phase 11C completion)
- **Date:** 2026-12-25 (UTC)
- **Normative Scope:** `docs/architecture/PHASE_11_PLAN.md` (`11D-edit`), `reports/PHASE_11_11A_DESIGN_REPORT.md`, `docs/tooling/SEMANTIC_EDITING.md`, `docs/tooling/AGENT_API.md`, `docs/compiler/RECOVERY_ENGINE.md`, `ADR-0002`, `ADR-0009`, `ADR-0034`, `ADR-0041`, `ADR-0042`, `ADR-0043`, `LANGUAGE_SPEC.md`, `COMPACT_PRO_EQUIVALENCE.md`.

---

## 1. Pre-Conditions & Verified Baseline (at `29287748316776dfbefb368de918b4e4abce0429`)

Checkout aligned cleanly to `origin/arena/74fa198f-nexa` (`tracked_on_remote=1116 missing=0 mismatches=0 extra_untracked=0`; PR #46 `OPEN`/`CLEAN`). Dual Rust toolchains provisioned in `/tmp`:

| Toolchain | Command | Baseline Result | Matches `PHASE_11_11C_REPORT.md`? |
| :--- | :--- | :--- | :--- |
| Rust `1.97.0` (`/tmp/arena-rust-installed/prefix/bin`) | `cargo test --workspace --lib --tests` | `1,124 passed / 0 failed across 100 suites` (`exit=0`, `/tmp/baseline-197.log`) | Exact match |
| Rust `1.100.1` (`/tmp/rust100-pkgs/rust/bin`, `-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd`) | `cargo test --workspace` | `1,192 passed / 0 failed across 132 suites (68 doctests across 32 crates)` (`exit=0`, `/tmp/baseline-100-combined.log`) | Exact match |

### Frozen-Crate Policy & ADR Allowlist

- **Frozen crates (`compiler/nexa-parser`, `compiler/nexa-sema`, `compiler/nexa-hir`):** **ZERO modifications** throughout Phase 11D (`git diff --stat 2928774..HEAD -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir` is empty). Per `ADR-0042 §2`, Phase 11D is implemented cleanly over existing public APIs of `nexa-lexer`, `nexa-token`, `nexa-parser`, `nexa-ast`, `nexa-source`, `nexa-sema`, `nexa-diag`, and `nexa-recovery::TxStore` without requiring an ADR allowlist widening.
- **`nexa-format`:** Unmodified (`OQ-EDT-01` remains explicitly OPEN); `compiler/nexa-edit` implements a lossless token-trivia overlay and localized trivia-preserving region formatter instead of calling comment-dropping `nexa_format::format_program`.

---

## 2. Step 1 — `compiler/nexa-edit` Foundation & Localized Editing (`11D-A` Unblocked)

### Implemented
- Added new workspace crate `compiler/nexa-edit` (`#![forbid(unsafe_code)]`, `#![warn(missing_debug_implementations)]`, zero external crates.io dependencies, wired in root `Cargo.toml`).
- `compiler/nexa-edit/src/source_index.rs`:
  - `LosslessSourceIndex` built read-only over `nexa_lexer::lex` + `nexa_parser::parse_lexed`.
  - Extracts 100% of `//` line comments, `///` doc comments, and nested `/* outer /* inner */ outer */` block comments verbatim with exact byte spans and attached-doc vs orphan/file-header comment ownership.
  - LF (`\n`) and CRLF (`\r\n`) detection and normalization (`LineEnding`).
  - `LANGUAGE_SPEC.md §2.4` identifier validator (`validate_identifier`: Unicode XID_Start/XID_Continue, NFC normalization, bidi-control rejection, reserved keyword rejection, `_` rejection).
  - `verify_comment_conservation`: mathematically verifies 100% of unrelated comments survive verbatim across every edit.
  - Principled Compact / Pro / Mixed surface detection using actual `nexa-parser` surface validation + lexical markers.
- `compiler/nexa-edit/src/patch.rs`:
  - `BytePatch`, `apply_byte_patches`, `EditError` with stable `AGT_*` codes.
  - Enforces strict UTF-8 character-boundary validation (`source.is_char_boundary`), non-overlapping sorted ranges, exact byte-for-byte `expected_old_text` verification, LF/CRLF preservation, and verified byte-exact inverse-patch round-trip.
- `compiler/nexa-edit/src/schema.rs` & `compiler/nexa-edit/src/surface.rs`:
  - Versioned schemas `nexa.semantic_edit.op/v1`, `nexa.semantic_edit.plan/v1`, `nexa.agent.patch/v1`, `nexa.semantic_edit.rollback/v1`, `EditTier` (`T0`–`T3`), `Adr0034GateStatus`, and deterministic canonical JSON rendering.
  - Surface-aware Compact ↔ Pro rendering helpers (`ast_type_to_source`, `validate_type_syntax`, `validate_declarations_syntax`, `format_use_import`, `validate_import_path` rejecting `*` wildcards).
- `compiler/nexa-edit/src/gates.rs`:
  - Token/AST/`SemanticModel`-aware `ADR-0009` T0–T3 classifier and `ADR-0034` Core ownership/safety fence evaluator (ignores comments and string literals).
- `compiler/nexa-edit/src/operations/localized.rs`:
  - `add_declaration` (`start_of_file`, `after_imports`, `after_symbol:<name>`, `end_of_file`; duplicate collision check via `nexa-sema`; header comment preservation).
  - `remove_declaration` (removes only declaration + directly attached doc comment; preserves previous-item comments and blank-line-separated orphan comments).
  - `update_import` (`add`, `remove`, `replace`; rejects `*` wildcards and removing active referenced imports; no-op on duplicates; preserves inline and adjacent comments).
  - `format_affected_region` (trivia-preserving localized formatter enforcing identical lexical token stream, 100% comment preservation, literal preservation, LF/CRLF preservation, and byte-identity outside region; rejects recovered AST and ranges splitting inside comments or literals).

### Step 1 Verification
- `cargo test -p nexa-edit --lib --tests` (Rust `1.97.0`): **10 passed / 0 failed** (`compiler/nexa-edit/tests/localized_editing.rs`).
- `cargo clippy -p nexa-edit --all-targets -- -D warnings` (Rust `1.97.0`): **0 warnings, 0 errors**.
- `cargo fmt -p nexa-edit -- --check`: **clean**.
- Frozen-crate audit: `git diff --stat 2928774..HEAD -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir` empty.

---

*(Step 2, Step 3, and Final Verification sections appended in subsequent gated commits.)*
