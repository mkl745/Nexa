# Phase 11 — Sub-Milestone 11C (`11C-nacr`, Workstream 4 — NACR Recovery Stages A–E) Report

- **Status:** IN PROGRESS (Steps 1–5 tracked incrementally; final exit gates verified in Step 5)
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
- **Commit:** *(recorded in Step 1 commit)*.
