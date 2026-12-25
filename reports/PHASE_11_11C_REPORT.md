# Phase 11 — Sub-Milestone 11C (`11C-nacr`, Workstream 4 — NACR Recovery Stages A–E) Report

- **Status:** COMPLETE (Phase 11C `11C-nacr` Steps 1–5 implemented, dual-toolchain verified, pushed to `origin/arena/74fa198f-nexa`, PR #46 `OPEN`/`CLEAN`)
- **Branch:** `arena/74fa198f-nexa`
- **Base Commit (verified baseline):** `6c59246` (`origin/arena/74fa198f-nexa`, PR #46 `OPEN`/`CLEAN`, base `main` `2e24431ef39651d2f42c7e2aa51943c7cecf9c02`)
- **Normative Basis:** `docs/architecture/PHASE_11_PLAN.md`, `reports/PHASE_11_11A_DESIGN_REPORT.md`, `docs/compiler/RECOVERY_ENGINE.md`, `docs/decisions/ADR-0043-nacr-stages-partial-builds-and-repair-audit.md`, `ADR-0005`, `ADR-0009`, `ADR-0031`, `ADR-0034`, `ADR-0041`.

---

## 1. Pre-Conditions, Checkout Alignment, and Verified Baselines

### 1.1 Checkout Drift Recovery
- On session start, local `arena/74fa198f-nexa` pointed to `2e24431` while all Phase 11A+11B files were present uncommitted on disk and `origin/arena/74fa198f-nexa` was already at `6c59246`.
- Verified all 1,099 tracked files from `origin/arena/74fa198f-nexa` matched disk byte-for-byte (`mismatches=0`), backed up pre-recovery porcelain state to `/tmp/nexa-drift-backup/status.txt`, and aligned the local branch via `git reset --mixed origin/arena/74fa198f-nexa` (zero force-push, zero history rewrite, clean working tree at `6c59246`).

### 1.2 Provisioned Dual Toolchains & Verified Baseline Match
- **Rust `1.97.0` (MSRV + `clippy` + `rustfmt`):** provisioned offline from PyPI `arena-rust-toolchain[all]==1.97.0` (`export PATH=/tmp/arena-rust-installed/prefix/bin:$PATH CARGO_HOME=/tmp/cargo-home`).
  - Command: `cargo build --offline --locked -p nexa && cargo test --offline --locked --workspace --lib --tests --no-fail-fast`
  - Result: **1,097 passed / 0 failed across 94 suites** — exact match to `reports/PHASE_11_11B_REPORT.md`.
- **Rust `1.100.1` (authoritative + `rustdoc`):** provisioned offline from PyPI `rustc-bin{,-driver,-llvm}==1.100.1` (`export PATH=/tmp/rust100/rust/bin:$PATH CARGO_HOME=/tmp/cargo-home100 RUSTFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd" RUSTDOCFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"`).
  - Command: `cargo test --offline --locked --workspace --no-fail-fast`
  - Result: **1,165 passed / 0 failed across 125 suites (Doc-tests: 68 passed across 31 crates)** — exact match to `reports/PHASE_11_11B_REPORT.md`.

---

## 2. Scope Followed & Frozen-Crate Policy

- **Planned 5-step execution:**
  1. **Step 1:** `compiler/nexa-recovery` crate foundation + Stage E atomic `.nexa/agent-tx/` store (`snapshots/<sha256>.snap`, append-only `audit.jsonl` implementing `nexa.nacr.audit/v1`, `index.json`) + SHA-256 pre-image-verified rollback + policy gates (`T2` approval, `T3` hard-block, `ADR-0034` Core fence, path escape & secret denylist).
  2. **Step 2:** Stage A deterministic `T1` syntax recovery (`--repair=off|syntax`) + Stage B advisory `T2` type/semantic suggestions & `T3`/ADR-0034 classifier.
  3. **Step 3:** Stage C failure isolation (`PackageGraph` packages, intra-package module/file DAG, UI component isolation for `--allow-partial`) + Stage D closed 4-state build model (`nexa.nacr.build_state/v1`, `COMPLETE | DEGRADED | PREVIEW_ONLY | FAILED`, `release_eligible == (state == COMPLETE)`, production CAS isolation, `.nexa/partial/` lifecycle in `compiler/nexa-build`).
  4. **Step 4:** CLI integration (`nexa build/check --repair=off|syntax|suggest`, `nexa check --keep-going`, `nexa preview --allow-partial`, `nexa repair status|diff|apply|rollback|audit`, `nexa clean` cleaning `.nexa/partial/`) + `preview/request` & `nexa-agent` compatibility + end-to-end CLI integration tests.
  5. **Step 5:** Full workspace dual-toolchain verification (`1.97.0` + `1.100.1` incl. doctests), `clippy -D warnings`, scoped `cargo fmt`, documentation (`docs/tooling/CLI.md`, `docs/compiler/RECOVERY_ENGINE.md`, `docs/release/KNOWN_LIMITATIONS.md`), and final acceptance report & handoff to 11D & 11F.
- **Frozen Crates:** `compiler/nexa-parser`, `compiler/nexa-sema`, and `compiler/nexa-hir` remain **100% unmodified** (zero freeze-lift ADR required).

---

## 3. Step-by-Step Implementation Log

### Step 1 — `compiler/nexa-recovery` Foundation & Stage E Atomic Transaction / Audit / Rollback Engine

- **Code delivered:**
  - Added `compiler/nexa-recovery` workspace crate (`Cargo.toml`, `Cargo.lock`, `compiler/nexa-recovery/Cargo.toml`) with zero external dependencies (`#![forbid(unsafe_code)]`, `#![warn(missing_debug_implementations)]`).
  - `compiler/nexa-recovery/src/codes.rs`: normative `AGT_*` error/policy codes (`AGT_PATH_ESCAPE`, `AGT_PREIMAGE_MISMATCH`, `AGT_TIER3_BLOCKED`, `AGT_CORE_WRITE_GATED`, `AGT_APPROVAL_REQUIRED`, `AGT_TX_NOT_FOUND`, `AGT_SNAPSHOT_CORRUPT`, `AGT_INVALID_PROPOSAL`, `AGT_WRITES_DISABLED`, `AGT_ALREADY_ROLLED_BACK`, `AGT_SECRET_REDACTED`, `AGT_INVALID_REQUEST`).
  - `compiler/nexa-recovery/src/json_util.rs`: deterministic sorted-key JSON serializer/parser helper over `nexa_http::Value`.
  - `compiler/nexa-recovery/src/audit.rs`: `AUDIT_SCHEMA_V1` (`"nexa.nacr.audit/v1"`), closed 6-variant `UserApprovalStatus` enum (`proposal_only | auto_t1_opt_in | user_approved | rejected | blocked_t3 | blocked_adr0034`), `RollbackState`, `DiagBrief`, `FileChange`, `InverseOperation`, `TestOutcomeSummary`, complete `AuditRecordV1` covering all mandatory Stage E fields from `RECOVERY_ENGINE.md §6.2`, and deterministic `unified_diff`.
  - `compiler/nexa-recovery/src/tx.rs`: `TxStore` managing `.nexa/agent-tx/{snapshots/<sha256>.snap, audit.jsonl, index.json}` with temp-file + fsync + atomic rename writes, workspace symlink/path containment (`AGT_PATH_ESCAPE`), secret-file denylist (`AGT_SECRET_REDACTED`), pre-image verified `apply_transaction`, zero-disk-write `record_proposal` & `reject_proposal`, policy-enforced `apply_proposal` & `apply_transaction` (`T0` write-refused, `T2` explicit approval required, `T3` hard-blocked `blocked_t3`, `ADR-0034` Core fence hard-blocked `blocked_adr0034`), and pre-image SHA-256 verified `rollback_tx` refusing to clobber manual user edits (`AGT_PREIMAGE_MISMATCH`) with 3-way/unified diff hints.
- **Tests added:** `compiler/nexa-recovery/tests/tx_audit_rollback.rs` + unit tests (7 new tests total: canonical JSON, closed approval enum, unified diff, byte-exact rollback + full `nexa.nacr.audit/v1` schema validation, manual user-edit rollback refusal `AGT_PREIMAGE_MISMATCH`, T2-approval & T3/ADR-0034 hard-block, path escape / secret denial / corrupt snapshot).
- **Verification:**
  - Rust `1.97.0`: `cargo test --offline --locked -p nexa-recovery --lib --tests` -> **7 passed / 0 failed**; `cargo clippy --offline --locked -p nexa-recovery --all-targets -- -D warnings` -> **0 warnings**; `cargo fmt -p nexa-recovery -- --check` -> **clean**.
  - Rust `1.100.1`: `cargo test --offline --locked -p nexa-recovery` -> **7 passed / 0 failed (incl. doctests)**.
- **Commit:** `5114815` (`feat(nexa-recovery): Step 1 - NACR crate foundation, Stage E atomic tx store, audit v1, verified rollback`).

---

### Step 2 — Stage A Deterministic `T1` Syntax Recovery & Stage B Advisory `T2` / Hard-Blocked `T3` Engine

- **Code delivered:**
  - `compiler/nexa-recovery/src/syntax.rs` (**Stage A**): lossless, comment- and literal-preserving UTF-8 syntax analyzer & opt-in `T1` repair engine (`analyze_syntax_recovery`, `apply_t1_in_memory`, `apply_t1_syntax_repair_file`, `apply_t1_syntax_repairs`):
    - Deterministic `T1` rules (`confidence >= 0.95`): `unclosed_delimiter` (unambiguous `{`, `(`, `]` and unterminated block comment `*/`), `pro_missing_semicolon` (Pro-surface missing `;` inserted before trailing whitespace/`//` comment), `non_nfc_identifier` (preserving `nexa-lexer` built-in `E0001` T1 fix), `match_arm_fat_arrow` (unambiguous `=` -> `=>` in match arm), and `missing_list_comma` (missing `,` between fields/variants/arms).
    - In-memory verification invariant: every candidate T1 rewrite is re-parsed with frozen `nexa-parser` and must strictly reduce error count with zero introduced diagnostics and zero deleted comments.
    - Hard guards: never mutates string/char/byte literal contents; detects `unsafe`, `extern "C"` / FFI, and auth/authz/crypto/payments/persistence/concurrency regions (`is_security_sensitive_region`) and refuses to auto-apply (`security_blocked_proposals` / `AGT_CORE_WRITE_GATED`); non-mechanical errors emit `T0` in-memory hints and remain errors (never silently exit `0`).
  - `compiler/nexa-recovery/src/semantic.rs` (**Stage B**): read-only advisory type/semantic suggestion engine (`analyze_semantic_suggestions`, `classify_diagnostics_advisory`, `suggest_from_diagnostics`, `record_semantic_proposals`, `apply_semantic_suggestion`, `is_t3_diagnostic_code`):
    - Advisory `T2` suggestions (`auto_applicable: false`, `user_approval_status: proposal_only`) for `E0101` (missing import / bounded Levenshtein spelling match against `SemanticModel::symbols`), `E0201` (unambiguous integer literal suffix upgrade & `?` propagation hint, strictly parsing only the `expected` clause before `found` and forbidding no-op edits), `E0203`, `E0210`, `E0212`, `E0220`, `W0201`, and general semantic guidance. Never writes to disk without explicit `--approve` / `approval_token` (`AGT_APPROVAL_REQUIRED` otherwise).
    - Hard-blocked `T3` (`blocked_t3`, `apply_blocked: true`, `AGT_TIER3_BLOCKED`) for `E0401`–`E0421`, `E0501`–`E0503`, `E0601`–`E0603`, `E0801`, `E0913`, `E0920`, and any edit touching authentication/authorization/cryptography/payments/persistence/concurrency/`unsafe`/FFI code (`ADR-0009` & `ADR-0034`).
- **Tests added:** `compiler/nexa-recovery/tests/stage_a_b_recovery.rs` (4 comprehensive integration/negative tests: unclosed brace comment-preserving T1 repair + byte-exact rollback, Pro missing `;` & match-arm `=>` comment preservation, string-literal non-mutation & `unsafe`/auth security blocking, T2 non-auto-application + explicit `--approve` gate + full `E0401`–`E0421`/`E0501`–`E0503`/`E0601`–`E0603`/`E0920` & payment-signature T3 hard-blocks).
- **Verification:**
  - Rust `1.97.0`: `cargo test --offline --locked -p nexa-recovery --lib --tests` -> **14 passed / 0 failed**; `cargo clippy --offline --locked -p nexa-recovery --all-targets -- -D warnings` -> **0 warnings**; `cargo fmt -p nexa-recovery -- --check` -> **clean**.
  - Rust `1.100.1`: `cargo test --offline --locked -p nexa-recovery` -> **14 passed / 0 failed (incl. doctests)**.
- **Commit:** `b248a3c` (`feat(nexa-recovery): Step 2 - Stage A T1 syntax recovery & Stage B advisory T2 / hard-blocked T3`).

---

### Step 3 — Stage C Failure Isolation & Stage D Closed 4-State Partial Build Model (`nexa.nacr.build_state/v1`)

- **Code delivered:**
  - `compiler/nexa-build/src/codes.rs`: allocated free non-colliding build diagnostic codes `E0850` (non-`COMPLETE` partial build refused for release/production emission) and `E0851` (production CAS write refused for non-`COMPLETE` build state) without colliding with `E0801–E0849`.
  - `compiler/nexa-build/src/recovery_state.rs` (**Stage D**):
    - Closed 4-state enum `BuildState` (`COMPLETE | DEGRADED | PREVIEW_ONLY | FAILED`) with strict parsing (`parse`), `release_eligible() == (self == Complete)`, `may_write_production_cas() == (self == Complete)`, `may_emit_production_artifact() == (self == Complete)`, and `build_exit_code()` (`0` iff `Complete`, `1` otherwise).
    - `BuildStateReport` (`nexa.nacr.build_state/v1`) enforcing `release_eligible == (build_state == COMPLETE)` and `provenance_incomplete == (build_state != COMPLETE)`, with deterministic JSON serialization & strict anti-misrepresentation-validated `from_json`.
    - Hard release & CAS guards: `assert_release_eligible` (`E0850`), `assert_production_cas_write_allowed` (`E0851`), `GuardedCas` (refuses production CAS mutation for `DEGRADED`/`PREVIEW_ONLY`/`FAILED`), `isolated_system_options` (`no_cache = true`), `write_partial_manifest` (atomically writes strictly under `.nexa/partial/manifest.json` and refuses `COMPLETE` with `E0850`), `read_partial_manifest`, and `clean_partial_dir`.
  - `.gitignore`: added `.nexa/partial/` (isolated generated partial metadata; `OQ-REC-01` for `.nexa/agent-tx/` intentionally left OPEN).
  - `compiler/nexa-recovery/src/isolation.rs` (**Stage C**):
    - **Package DAG isolation (`isolate_package_dag`):** deterministic topological isolation across independent workspace packages; preserves all failed-package diagnostics verbatim, blocks cascading false soundness by marking dependents `SkippedDueToFailedDependency` with explicit `skipped_due_to`, completes independent error-free packages, detects cycles (`E0120`).
    - **Module/File DAG isolation (`isolate_source_files`):** `--keep-going` intra-package module/file isolation over frozen `nexa-parser` + `nexa-sema` public APIs (`OQ-REC-02` remains explicitly OPEN); preserves failed diagnostics verbatim, explicitly reports `skipped_due_to` blast radii, completes independent healthy files.
    - **UI Component transitive-closure isolation (`isolate_ui_components`, `extract_previewable_component_source`):** `--allow-partial` component isolation computing each component's transitive call/type dependency closure across components & helpers; healthy independent components are marked `previewable: true`, broken components retain verbatim diagnostics, dependents of broken components/helpers are marked `skipped_due_to` and never falsely previewed; root component failure yields `FAILED`, partial healthy preview yields `PREVIEW_ONLY` with `provenance_incomplete: true` and `STATIC ANALYSIS` badge (`ADR-0031`).
- **Tests added:** `compiler/nexa-build/src/recovery_state.rs` unit tests (closed 4-state enum, anti-misrepresentation JSON tampering rejection, CAS isolation, `.nexa/partial/manifest.json` lifecycle & clean) + `compiler/nexa-recovery/tests/stage_c_d_isolation.rs` (4 integration & negative tests: package DAG isolation, `--keep-going` module isolation & false-soundness prevention, UI component partial preview & closure extraction, broken root returns `FAILED`).
- **Verification:**
  - Rust `1.97.0`: `cargo test --offline --locked -p nexa-build -p nexa-recovery --lib --tests` -> **53 passed / 0 failed** (`nexa-build`: 38, `nexa-recovery`: 15); `cargo clippy --offline --locked -p nexa-build -p nexa-recovery --all-targets -- -D warnings` -> **0 warnings**; `cargo fmt -p nexa-build -p nexa-recovery -- --check` -> **clean**.
  - Rust `1.100.1`: `cargo test --offline --locked -p nexa-build -p nexa-recovery` -> **53 passed / 0 failed (incl. doctests)**.
- **Commit:** `7e75a4a` (`feat(nexa-build,nexa-recovery): Step 3 - Stage C failure isolation & Stage D build_state v1 CAS isolation`).

---

### Step 4 — CLI (`nexa` Binary) & `preview/request` (`nexa-agent`) Integration + End-to-End Tests & Docs

- **Code delivered:**
  - `compiler/nexa/Cargo.toml` & `Cargo.lock`: wired `nexa-recovery.workspace = true` into `nexa` and `nexa-agent`.
  - `compiler/nexa/src/repair_cli.rs`:
    - `RepairMode` (`off` [default] | `syntax` | `suggest`) with strict `parse` (unknown values rejected with exit `2`, never coerced).
    - `run_repair_cli` implementing all five normative Stage E CLI commands from `RECOVERY_ENGINE.md §7.2`: `nexa repair status [--json] [--root <dir>]`, `nexa repair diff <tx_id> [--root <dir>]`, `nexa repair apply <proposal_id> [--approve] [--approval-token <tok>] [--root <dir>]`, `nexa repair rollback <tx_id> [--root <dir>]`, and `nexa repair audit [--since <tx_id>] [--json] [--root <dir>]`.
    - CLI integration helpers for opt-in `--repair=syntax`, read-only `--repair=suggest`, `--keep-going` (file, directory, and package mode), `--allow-partial` preview component isolation (`isolate_partial_preview_component`), `record_failed_partial_state` (writes `.nexa/partial/manifest.json` with `FAILED` / `release_eligible: false`, never touching production CAS), and `clean_workspace_partial`.
  - `compiler/nexa/src/main.rs` & `compiler/nexa/src/file_mode.rs`:
    - Added `--repair=off|syntax|suggest`, `--keep-going`, and `--allow-partial` to `GlobalOpts`, `parse_args`, `merge_eq_flag`, `cmd_run`, and `print_help`.
    - Enforced `nexa build` & `nexa check` NACR semantics in both package and single-file modes (`--repair=off` default zero writes, `--repair=syntax` opt-in reversible Stage A + audit + strict non-zero exit on remaining errors, `--repair=suggest` read-only Stage A/B advisory proposals, `--allow-partial` refused on `nexa build` with `E0850` and exit `1`).
    - Wired `nexa check --keep-going` (Stage C isolation across files/dirs/packages, preserved diagnostics, `skipped_due_to`, `.nexa/partial/manifest.json` `DEGRADED`, exit `1` unless `COMPLETE`).
    - Wired `nexa preview --allow-partial` (`evaluate_preview` / `cmd_preview`) using Stage C UI component isolation + Stage D `PREVIEW_ONLY` + `provenance.incomplete = true` (`ADR-0031`), exiting `0` ONLY when the requested root component succeeded with labeled `PREVIEW_ONLY` provenance and `1` otherwise.
    - Updated `cmd_clean` to remove `.nexa/partial/` without touching source files or `.nexa/agent-tx/`.
  - `compiler/nexa-recovery/src/tx.rs` & `lib.rs`: exported `TxIndex`, `IndexedTxEntry`, `TxStore::load_index`, and `RepairTier`; hardened `apply_proposal` so `T3` proposals ALWAYS fail immediately with `AGT_TIER3_BLOCKED` and append `blocked_t3` to `audit.jsonl` even when `edits` is empty.
  - `compiler/nexa-agent/src/build_test_preview.rs`: aligned `preview/request` `allow_partial: true` with Stage C UI component isolation (`isolate_ui_components` + `extract_previewable_component_source`) and Stage D `PREVIEW_ONLY` / `provenance.incomplete = true` (`ADR-0031`), preserving 100% of Phase 11B read-only guarantees and existing broken-root fallback behavior.
  - `docs/tooling/CLI.md`: documented `--repair=off|syntax|suggest`, `--keep-going`, `--allow-partial`, `nexa clean` partial cleanup, and `nexa repair status|diff|apply|rollback|audit`.
- **Tests added:**
  - `compiler/nexa/tests/nacr_cli_e2e.rs` (11 end-to-end CLI tests driving `CARGO_BIN_EXE_nexa`: invalid `--repair` exit `2`, default `--repair=off` immutability & CAS isolation, `nexa build --allow-partial` `E0850` refusal, `--repair=syntax` reversible repair + `repair status|diff|audit|rollback` byte-exact rollback, manual user-edit rollback refusal `AGT_PREIMAGE_MISMATCH`, unfixable `--repair=syntax` never exiting `0`, read-only `--repair=suggest` + `T2` explicit `--approve` & rollback, `T3` apply hard-blocked `AGT_TIER3_BLOCKED` even with `--approve`, `nexa check --keep-going` Stage C isolation & exit `1`, `nexa preview --allow-partial` sibling component isolation with `incomplete: true` & broken-root exit `1`, `nexa clean` removing `.nexa/partial/` without touching source or `.nexa/agent-tx/`).
  - `compiler/nexa-agent/tests/nacr_preview_isolation.rs` (1 end-to-end JSON-RPC 2.0 test verifying `preview/request` `allow_partial: true` isolates a broken sibling UI component, renders labeled `SIMULATED PREVIEW` SVG with `provenance.incomplete = true` and `partial_report.release_eligible = false`, preserves strict `FAILED` default and broken-root non-fabrication, and writes zero files under workspace `target/`).
- **Verification:**
  - Rust `1.97.0`: `cargo fmt` + `cargo clippy --offline -p nexa-build -p nexa-recovery -p nexa-agent -p nexa --all-targets -- -D warnings` -> **0 warnings**; `cargo fmt -p nexa-build -p nexa-recovery -p nexa-agent -p nexa -- --check` -> **clean**; `cargo test --offline --locked -p nexa-build -p nexa-recovery -p nexa-agent -p nexa --lib --tests` -> **124 passed / 0 failed across 20 suites** (`nexa`: 42, `nexa-agent`: 29, `nexa-build`: 38, `nexa-recovery`: 15).
  - Rust `1.100.1`: `cargo test --offline --locked -p nexa-build -p nexa-recovery -p nexa-agent -p nexa` -> **124 passed / 0 failed (incl. doctests)**.
- **Commit:** `85956be` (`feat(nexa,nexa-agent): Step 4 - NACR CLI & preview/request integration and E2E tests`).

---

### Step 5 — Final Dual-Toolchain Verification, Known Limitations & Handoff

- **Documentation updated:**
  - `docs/tooling/CLI.md` (updated in Step 4) and `docs/release/KNOWN_LIMITATIONS.md` (added `## Phase 11C NACR Recovery Stages A–E` explicitly keeping `OQ-REC-01`, `OQ-REC-02`, `OQ-UI-22`, `OQ-UI-23`, `OQ-PRV-01..04`, and `OQ-AGT-01` OPEN and stating all bounded limits honestly).
- **Full Workspace Test Count Reconciliation (Before -> After):**
  - **Rust `1.97.0` (MSRV + `clippy` + `rustfmt`):**
    - Baseline (`6c59246`): `1,097 passed / 0 failed across 94 suites`
    - Final (`85956be` + Step 5): **`1,124 passed / 0 failed across 100 suites`** (**+27 passed, +6 suites, 0 failed**)
  - **Rust `1.100.1` (authoritative + `rustdoc`):**
    - Baseline (`6c59246`): `1,165 passed / 0 failed across 125 suites (Doc-tests: 68 passed across 31 crates)`
    - Final (`85956be` + Step 5): **`1,192 passed / 0 failed across 132 suites (Doc-tests: 68 passed / 0 failed across 32 crates: nexa_async=1, nexa_runtime_core=1, tinyvec=63, unicode_ident=2, unicode_normalization=1)`** (**+27 passed, +7 suites, 0 failed, 0 doctest regressions**)
- **Static & Hygiene Gates:**
  - `cargo clippy --offline --locked -p nexa-build -p nexa-recovery -p nexa-agent -p nexa --all-targets -- -D warnings` (Rust `1.97.0`): **0 warnings**.
  - Scoped `cargo fmt --check` across all 28 owned non-vendor/non-frozen crates (Rust `1.97.0`): **clean (`exit 0`)**.
  - Frozen-crate audit (`git diff --stat 6c59246..HEAD -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir`): **empty (0 files modified; no freeze-lift ADR required)**.
  - PR #46 (`https://github.com/mkl745/Nexa/pull/46`): `OPEN`, `CLEAN`, branch `arena/74fa198f-nexa`, base `main`.

---

## 4. Normative Acceptance Criteria Verification (`RECOVERY_ENGINE.md §9` & `PHASE_11_PLAN.md`)

| Criterion | Verified Evidence |
|---|---|
| **1. Reversibility (100% byte-exact)** | Verified in `nexa-recovery/tests/tx_audit_rollback.rs`, `stage_a_b_recovery.rs`, and `nexa/tests/nacr_cli_e2e.rs` (`cli_repair_syntax_opt_in_repairs_reversibly_audits_and_rolls_back_byte_exactly`, `cli_repair_suggest_is_read_only_and_t2_requires_explicit_approve_via_cli`). |
| **2. Audit completeness (`nexa.nacr.audit/v1`)** | Verified in `audit::tests::closed_approval_enum_round_trips_all_six_variants`, `tx_audit_rollback.rs`, and `nacr_cli_e2e.rs` (`nexa repair audit`, `nexa repair audit --since <tx_id> --json`) with all 10 mandatory fields & closed 6-variant `user_approval_status`. |
| **3. Uncertain semantic changes require explicit approval** | Negative tests in `stage_a_b_recovery.rs` and `nacr_cli_e2e.rs` (`cli_repair_suggest_is_read_only_and_t2_requires_explicit_approve_via_cli`) prove `--repair=off`, `--repair=syntax`, and `--repair=suggest` never apply `T2` edits, and `nexa repair apply <id>` fails with `AGT_APPROVAL_REQUIRED` until `--approve` / `--approval-token` is provided. |
| **4. Tier 3 & ADR-0034 hard-block** | Negative tests in `tx_audit_rollback.rs`, `stage_a_b_recovery.rs`, and `nacr_cli_e2e.rs` (`cli_repair_apply_t3_proposal_is_hard_blocked_even_with_approve`) prove auth/authz/crypto/payments/persistence/concurrency/`unsafe`/FFI/`E0401`–`E0421`/`E0501`–`E0503`/`E0601`–`E0603`/`E0920` and `ADR-0034` items are always rejected (`blocked_t3` / `blocked_adr0034`, `AGT_TIER3_BLOCKED`) even with `--approve`. |
| **5. Partial builds never release & CAS isolation** | Negative tests in `nexa-build/src/recovery_state.rs`, `stage_c_d_isolation.rs`, and `nacr_cli_e2e.rs` (`cli_build_allow_partial_is_refused_with_e0850_and_exit_1`, `cli_build_default_repair_off_never_mutates_source_and_exits_1`, `cli_preview_allow_partial_isolates_broken_sibling_component_and_labels_incomplete`) verify `release_eligible == (state == COMPLETE)`, production CAS untouched on non-`COMPLETE`, `.nexa/partial/` cleaned by `nexa clean` without touching source or `.nexa/agent-tx/`, and `nexa build` exits `1` unless `COMPLETE`. |
| **6. User-edit safety on rollback (`AGT_PREIMAGE_MISMATCH`)** | Negative tests in `tx_audit_rollback.rs` and `nacr_cli_e2e.rs` (`cli_repair_rollback_refuses_manual_user_edits_with_exit_1`) prove rollback verifies SHA-256 and refuses to clobber manual edits with `AGT_PREIMAGE_MISMATCH` and exit `1`. |
| **7. Frozen crates untouched** | `git diff --stat 6c59246..HEAD -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir` is empty. |
| **8. OPEN questions preserved** | `OQ-REC-01`, `OQ-REC-02`, `OQ-UI-22`, `OQ-UI-23`, `OQ-PRV-01..04`, and `OQ-AGT-01` all remain explicitly **OPEN** in docs and report. |

---

## 5. Commits Pushed on `arena/74fa198f-nexa` (Phase 11C)

1. `5114815` — `feat(nexa-recovery): Step 1 - NACR crate foundation, Stage E atomic tx store, audit v1, verified rollback`
2. `b248a3c` — `feat(nexa-recovery): Step 2 - Stage A T1 syntax recovery & Stage B advisory T2 / hard-blocked T3`
3. `7e75a4a` — `feat(nexa-build,nexa-recovery): Step 3 - Stage C failure isolation & Stage D build_state v1 CAS isolation`
4. `85956be` — `feat(nexa,nexa-agent): Step 4 - NACR CLI & preview/request integration and E2E tests`
5. `ca1a414` — `docs(nacr): Step 5 - Phase 11C known limitations, dual-toolchain verification & final report`

---

## 6. Gates, Honest Limits & Handoff to Phase 11D & 11F

### Delivered Interfaces Ready for Downstream Sub-Milestones
- **For Phase 11D (`nexa-agent` write-gating & `AGENT_API.md` integration):**
  - `nexa_recovery::TxStore` (`.nexa/agent-tx/{snapshots/<sha256>.snap, audit.jsonl, index.json}`), `nexa.nacr.audit/v1`, `rollback_tx` (`AGT_PREIMAGE_MISMATCH`), `record_proposal` / `apply_proposal` / `reject_proposal`, and `nexa_build::{BuildState, BuildStateReport}` (`nexa.nacr.build_state/v1`) + `.nexa/partial/manifest.json` are all built, tested, and ready for 11D's gated JSON-RPC methods (`patch/preview`, `patch/apply`, `patch/rollback`, `build/incremental` syntax repair).
  - Existing `nexa agent serve` remains read-only by default (`AGT_WRITES_DISABLED` / `AGT_UNSUPPORTED_CAPABILITY` preserved from 11B), and `preview/request` `allow_partial: true` already integrates Stage C/D component isolation.
- **For Phase 11F (Release / Studio / E2E integration):**
  - CLI flags `--repair=off|syntax|suggest`, `--keep-going`, `--allow-partial`, `nexa repair status|diff|apply|rollback|audit`, `nexa clean` partial cleanup, and `nexa.nacr.build_state/v1` / `nexa.nacr.audit/v1` schemas are finalized and verified under both MSRV `1.97.0` and `1.100.1`.

### Explicit OPEN Questions (NOT Resolved in 11C)
- `OQ-REC-01` (VCS tracking & GC policy for `.nexa/agent-tx/` snapshots)
- `OQ-REC-02` (deeper intra-package partial `SemanticModel` extraction in frozen `nexa-sema`)
- Existing open items preserved: `OQ-UI-22`, `OQ-UI-23`, `OQ-PRV-01..04`, `OQ-AGT-01`.

### Stop Condition
Phase 11C (`11C-nacr`) is **COMPLETE**. Stopping here per instructions; Phase 11D and later sub-milestones are NOT started.


