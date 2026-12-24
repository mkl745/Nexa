# Hygiene Fix Report — Restore CI Validity and Close Audit Findings

**Date:** 2026-12-19
**Branch:** `arena/54a23819-nexa` (PR #45, open)
**Engineer session:** Hygiene fix (pre-Phase-10), follow-up to `PROJECT_AUDIT.md`
(`efebe40`)
**Overall status:** `PASSED_WITH_DOCUMENTED_LIMITATIONS` — all six findings
carried code/docs changes and commits (hard gate met); F-01/F-03/F-05/F-02/F-08
are observed in CI; F-04's audited scope is fixed and verified but 7 clippy
lints in frozen crates keep the workspace `-D warnings` gate red by design of
the freeze — recorded as a `BLOCKED` sub-gap with exact plans.

---

## 0. Baseline (pre-check) — PASSED

| Check | Expected (audit) | Observed | Match |
|---|---|---|---|
| `cargo test --workspace --offline --no-fail-fast` | 910 / 0 / 0 across 75 harnesses | **910 / 0 / 0 across 77 result lines** (75 harnesses + 2 sum line variants), 28 doctest targets rustdoc-limited | exact |
| Toolchain | 1.97.0 | 1.97.0 | yes |

Baseline output: captured before any edit (`/tmp/hf_baseline.txt` in the session
log; identical counts re-verified after every fix batch). Policy: match ⇒
proceed. Matched.

## 0.1 Frozen-file integrity — PASS

`git diff --name-only efebe40..HEAD | grep -E 'compiler/(nexa-parser|nexa-sema|nexa-hir)/'`
→ **empty**. This session touched **zero** frozen files (the one prior
documented exception, ADR-0022 `nexa-hir/src/lower.rs`, predates this session
and was part of a verified Phase 09 fix).

---

## F-01 — ci.yml job id invalid identifier — `PASSED_WITH_DOCUMENTED_LIMITATIONS`

**Finding (audit F-01):** job id `msrv-floor-1.97` is not a valid YAML
identifier; runs can fail workflow validation/scheduling.

**Fix:** renamed to `msrv-floor-1-97` (hyphen form). Commit **`bb1d920`**.
Validation: PyYAML parse + targeted key-rename regex check — all jobs
(yaml keys = exactly the audit's list) parse and the renamed key is valid.

**Follow-up fix (observed CI):** the first post-fix runs (below) revealed a
second defect in the same job: `Verify MSRV toolchain` failed because the
repository `rust-toolchain.toml` (channel 1.100.1) directory override outranks
the `dtolnay/rust-toolchain` default, so `rustc --version` reported 1.100.1
and `grep -q 1.97.0` exited 1. Fixed by forcing `RUSTUP_TOOLCHAIN: "1.97.0"`
at job level — the gate is **strengthened** (genuinely exercised on 1.97.0),
not weakened (grep unchanged; pinned-channel coverage stays in the OQ-1 job).
Commit **`a2655f1`**.

**Observed runs (API-verified):**

| Run | SHA | Result |
|---|---|---|
| 50543242553 / 50543247246 | `bb1d920` | run `failure` — all 5 jobs **scheduled and executed** (F-01 validity goal met; prior runs failed at 0 s with zero jobs). Jobs: Docs=fail (F-05 content), MSRV=fail at *Verify MSRV toolchain* (override bug above), OQ-1=fail at *Build, lint, test* (recorded content), Interop=**success** |
| 50545530282 / 50545534178 | `60dcceb` | run `failure` — Docs=**success** (F-05 fixed), Interop=**success**, MSRV=fail (pre-`a2655f1` verify step), OQ-1=fail |
| 50545659104 / 50545662748 | `a2655f1` | run `failure` — Docs=**success**, Interop=**success**, MSRV: *Verify MSRV toolchain* **success** (fix verified), *Format, lint and test on the MSRV floor* **failure** (see below), OQ-1=red (continue-on-error) |

**Honest statement:** the workflow is now valid, the job runs, and its
toolchain verification is green. The run-level conclusion remains `failure`
because the MSRV gate step still executes `cargo fmt --all -- --check` (fails
on the 256 recorded F-03 diffs) and, behind it, `cargo clippy … -D warnings`
(the 7 frozen F-04-BLOCKED lints). **The gate was deliberately not weakened**;
making the run green requires either the frozen-stage exemption (F-04 gap) or
a policy decision on vendored formatting. Concretely, on `a2655f1` the step
fails at `cargo fmt --all -- --check` (locally reproduced: exit 1, 256 diffs),
so `clippy`/`test` sub-commands do not execute in that step.

## F-03 — fmt gate red on vendor and frozen code — `PASSED_WITH_DOCUMENTED_LIMITATIONS`

**Fix:**
1. `vendor/text-shaper/libm/Cargo.toml`: pruned `members` to the three vendored
   crates (`libm`, `libm-test`, `libm-test-macros`), removing the upstream-only
   `build`, `ci`, `crates`, `examples` entries. Note for `cargo metadata`:
   the entries were already inert (those trees are excluded from the vendored
   source), so this is a manifest-truthfulness fix with zero behavioral change.
   `vendor/text-shaper/README.md` gains patch 7 documenting it (matches the
   no-patch-history-rewriting convention). Commit **`bb51eea`**.
2. `cargo fmt` applied to all first-party **non-frozen** crates (25 crates,
   32 files: nexa-ui 23, nexa-codegen-c 9). Commit **`85849c4`**.
   `cargo test --workspace` re-run afterwards: 910/0/0 unchanged.

**Remaining diffs — record-only (gate unchanged):** `cargo fmt --all -- --check`
exits 1 with **256** file diffs: **223 vendored** (rustybuzz 133,
ttf-parser 87, text-shaper 3) + **33 frozen** (nexa-parser 11, nexa-sema 22;
nexa-hir already clean). Vendored files stay byte-exact for provenance
(`vendor/text-shaper/README.md` §2); frozen files stay untouched per the
freeze. Verified: all 25 non-frozen crates pass `cargo fmt -p <crate> -- --check` (exit 0).

## F-04 — `clippy::large_enum_variant` in nexa-ast — `PASSED_WITH_DOCUMENTED_LIMITATIONS`, frozen remainder `BLOCKED`

**Audited scope — FIXED.** Box-ing was the preferred option but is impossible
without editing frozen stages: the affected payloads cross ~40
construction/match sites living in FROZEN `nexa-parser` (~14),
`nexa-sema` (6), `nexa-hir` (14) and their frozen tests, plus only 1–2 in
non-frozen code. Falling back to the sanctioned documented-allow option:
5 `#[allow(clippy::large_enum_variant)]` attributes with F-04b carry-over
comments (box the large payloads when the freeze lifts) on
`ItemKind` (Item@86), `ComponentBody` (ComponentBody@863), `ViewEntry`
(ViewEntry@966), `ViewNode` (ViewNode@975), `ViewArmBody` (ViewArmBody@1106 —
the 5th enum, which the audit missed because its clippy run aborted at the
first errors). AST semantics unchanged. Commit **`5243fd3`**.

Verification (1.97.0, requirement met):
- `cargo fmt -p nexa-ast -- --check` → exit 0
- `cargo clippy -p nexa-ast --all-targets -- -D warnings` → **exit 0, zero
  warnings** (log: `/tmp/cl_nexa-ast.txt` — "Finished `dev` profile")
- **1.100.1 parity carry-over:** the pinned toolchain is unobtainable in this
  sandbox; parity is observable only in CI's OQ-1 job (see §2). Any
  1.100.1-specific delta is a recorded carry-over.

**F-04 extension (newly surfaced lints — same gate).** With nexa-ast clean,
`cargo clippy --workspace --all-targets -- -D warnings` reached further crates
and surfaced lints the audit's aborted run never reported (its "4 errors"
undercounted both the 5th enum and everything downstream). Attribute-mapped
by output path:

*Non-frozen — FIXED (22 lints), commit **`135bb7e`**:*
- `nexa-ui` (15): hash-constant digit grouping ×2 (**value `1_469_598_103_934_665_603`
  preserved bit-exactly** — it is *not* the FNV-1a basis and must not be
  "corrected"; C ABI `nx_ui_key_*` stable), documented `allow(clippy::should_implement_trait)`
  on `Key::from_str` (mirrors C ABI naming; trait-ifying is a semantics change
  deferred to F-04b), `sort_by_key` with `Reverse`, 3 unused test imports,
  documented `allow(clippy::too_many_arguments)` on `arrange_flow` (8-arg
  signature is API-visible; regroup deferred to F-04b), redundant `as i32`
  cast, elided lifetimes ×2 fns, dead test helper `pipeline()`, redundant
  `let root_ctx = root_ctx;`, unit-returning `let _ =`, 2 previously
  `#[must_use]`-dropped `set_intrinsic_size` Results now `.unwrap()` (file
  convention), `&PathBuf` → `&Path` in all 5 ABI smoke-test helpers.
- `nexa-codegen-c` (6): `collapsible_if` ×2 → let-chains (edition 2024),
  `needless_range_loop` ×3 → `enumerate()`, `err().expect` → `unwrap_or_else`
  panic form.
- `nexa-build` (1): `pattern_references_ui` drops its recursion-only `hir` param.

Verified: per-package `cargo clippy -p <crate> --all-targets -- -D warnings`
exits **0** for every non-frozen crate (nexa-ui, nexa-codegen-c, nexa-build
re-verified after fixes; nexa-source … nexa-server, nexa-bench clean in the
sweep). Workspace tests after the batch: **910 / 0 / 0** (unchanged).

*Frozen — `BLOCKED` (7 lints; Rule 1 forbids editing; exact gap + minimal fix plans):*

| # | File:Line | Lint | Minimal fix (when the freeze lifts / under a narrow exemption) |
|---|---|---|---|
| 1 | `compiler/nexa-parser/tests/ui_pro.rs:649` | `collapsible_if` | merge `else if trailing_semi { if let … }` into a let-chain |
| 2 | `compiler/nexa-sema/src/diag_codes.rs:123` | dead-code: `pub(crate) const W1002` | delete the unused const (or wire it into the diagnostic table) |
| 3 | `compiler/nexa-sema/src/builtins.rs:2140` | `type_complexity` | introduce a type alias for the `(name, params, ids, bounds)` table row |
| 4 | `compiler/nexa-sema/src/check/ui.rs:366` | `while_let_loop` | mechanical loop→`while let` rewrite |
| 5 | `compiler/nexa-hir/src/lower.rs:656` | `let_and_return` | return the expression directly |
| 6 | `compiler/nexa-hir/src/lower.rs:951` | `too_many_arguments` (9/7) | regroup params into a struct — **semantic-surface change; needs HIR review** |
| 7 | `compiler/nexa-hir/src/lower.rs:1899` | `while_let_loop` | mechanical loop→`while let` rewrite |

All 7 are behavior-preserving except #6 (parameter regrouping touches a frozen
API). **Recommendation:** grant a narrow, recorded freeze exemption limited to
these 7 mechanical edits (with #6 either excepted or done under HIR review), or
carry them into the F-04b unfreeze. Until then the workspace
`clippy -D warnings` gate is honestly red on frozen code only.

## F-05 — docs link check fails on vendor/** — `PASSED` (observed green)

**Fix:** the `verify-specs-and-spikes` link check now skips `vendor/` (and
`target/`) paths, with a comment stating why: vendored upstream READMEs
reference files their build-only-material patches drop (libm
`CONTRIBUTING`/`LICENSE-*`, rustybuzz `benches`, ttf-parser `c-api`/…), and
vendored text must stay byte-exact. First-party docs were already clean and
are fully checked. Commit **`52f8f0b`**.

**Verification:** the exact CI snippet run locally → `OK: 174 markdown files,
0 broken relative links` (before F-08 files) and `OK: 180 markdown files,
0 broken relative links` (after). **Observed green in CI**: job
`Docs, Links & Phase 1-2 Spikes` = `success` on runs 50545530282/50545534178
(`60dcceb`) and 50545659104/50545662748 (`a2655f1`) — including the two
python spike steps (ADR-0002 dual-surface, ADR-0004/OQ-2 ownership), which
pass.

## F-02 — android-9g.yml all runs fail — `PASSED` (observed GREEN)

**Diagnosis.** All 4 historical runs failed identically: steps 1–5 (checkout,
JDK, Android SDK/NDK, Rust 1.97.0 + Android targets) succeed; step 6
"Cross-check nexa-ui for Android ABIs" exits 101. Step logs are not retrievable
from this sandbox (`gh run view --log` and the logs API redirect to
`productionresultssa3.blob.core.windows.net`, which is blocked); the
check-runs annotations carried only `Process completed with exit code 101`.

**Confirmed hypothesis:** the repo's `rust-toolchain.toml` pins channel
**1.100.1** with `targets = ["x86_64-unknown-linux-gnu"]`. A toolchain-file
directory override outranks the `dtolnay/rust-toolchain` default, so `cargo`
selects 1.100.1 with **no Android `std` installed** → `E0463 can't find crate
for 'core'` → exit 101. (The same override class independently broke the
MSRV verify step in ci.yml — see F-01 — which corroborates the mechanism.)

**Fix (commit `0a3d1a3`):** `rustup target add aarch64-linux-android
x86_64-linux-android` for whichever channel the override selects (no-op when
the dtolnay channel is active), plus toolchain diagnostics
(`rustup show active-toolchain`, `rustc -vV`, installed targets) and a
failure-tail `::error::` annotation (the ci.yml interop precedent) so the real
cargo error is visible via the checks API without log access.

**Observed green:** run **50545534173** (`60dcceb`) → job "Build Nexa UI for
Android (API 35+, NDK r28+)": **success** (after 4/4 prior failures); run
**50545662728** (`a2655f1`) → **success** again. Only remaining annotations
are the pre-existing Node-20-deprecation warnings for
`actions/checkout@v4`/`actions/setup-java@v4`/`android-actions/setup-android@v3`
(benign runner notices). Tool note: `gh workflow run android-9g.yml` returns
HTTP 403 ("Resource not accessible by integration") with this token — but the
workflow's `on: push` trigger runs it on every push, so verification runs are
reachable and were observed.

## F-08 — root documentation missing — `PASSED` (observed green)

Contract §14 artifacts created (commit **`60dcceb`**, all with real content —
no placeholders — written from `project.md` with the audit's honest status):

| File | Content |
|---|---|
| `README.md` | overview, two-surface story, honest status (Phase 09 `INCOMPLETE`, Phase 10 not started), quick start (real commands), repo + docs maps |
| `CONTRIBUTING.md` | contract ground rules (status vocabulary, frozen stages, honesty), setup, PR gates, report expectations |
| `CHANGELOG.md` | Unreleased + **explicit license decision record** + Phase 01–09 summary |
| `SECURITY.md` | reporting path, design commitments (forbid-unsafe, vendored audit, keystore env-only), known security-relevant limitations |
| `LICENSE` | **dual MIT OR Apache-2.0** full texts under a choice notice; the decision (matching `Cargo.toml`'s `license = "MIT OR Apache-2.0"`) is recorded in `CHANGELOG.md` dated 2026-12-19 |
| `docs/testing/TESTING.md` | test taxonomy, run commands, expected numbers (910/0/0, 75 harnesses), environment limitations (rustdoc, flaky `concurrent_clients_are_all_served`, OQ-3 device gap) |
| `docs/guides/GETTING_STARTED.md` | toolchain provisioning, first program walkthrough, reading map |

Verified: docs link check green with the new files (180 markdown files,
0 broken relative links) and the CI `Docs, Links & Phase 1-2 Spikes` job
observed `success` (see F-05).

---

## 2. CI observation matrix (2026-12-19)

| Workflow / run | SHA | Conclusion | Attribution |
|---|---|---|---|
| Nexa CI 50543242553/47246 | `bb1d920` | failure | Jobs now schedule (F-01 met). Docs fail = F-05 (fixed later); MSRV fail = toolchain-override verify step (fixed `a2655f1`); OQ-1 fail = recorded content |
| Nexa CI 50545530282/34178 | `60dcceb` | failure | Docs **green**, Interop **green**; MSRV pre-`a2655f1`; OQ-1 red |
| Nexa CI 50545659104/62748 | `a2655f1` | failure | Docs **green**, Interop **green**, MSRV verify **green**; MSRV gate step red on the recorded F-03 fmt content (256 diffs) — gate not weakened. OQ-1 red (continue-on-error) on `Build, lint and test complete workspace` = same recorded fmt/clippy content on channel 1.100.1 (1.100.1 parity carry-over; per-step cargo output not retrievable from this sandbox) |
| Android 9G 50545534173 | `60dcceb` | **success** | F-02 fix verified green (first green run after 4/4 failures) |
| Android 9G 50545662728 | `a2655f1` | **success** | re-verified |

Not observed / not reachable from this sandbox: CI doc-test step output
(rustdoc-bearing pinned toolchain; step not reached past the lint gate),
individual cargo error text in logs (results-host blocked; annotations used).

## 3. Verification commands and outputs (local, Rust 1.97.0)

| Command | Result |
|---|---|
| `cargo test --workspace --offline --no-fail-fast` | **910 / 0 / 0** (75 harnesses; 28 doctest targets rustdoc-limited) — before and after all fixes |
| `cargo fmt -p nexa-ast -- --check` | exit 0 |
| `cargo clippy -p nexa-ast --all-targets -- -D warnings` | exit 0, zero warnings |
| `cargo clippy -p nexa-ui --all-targets -- -D warnings` | exit 0 |
| `cargo clippy -p nexa-codegen-c --all-targets` (own-file attribution) | 0 warnings |
| `cargo clippy -p nexa-build --all-targets` (own-file attribution) | 0 warnings |
| `cargo clippy -p <each of 25 non-frozen crates> --all-targets -- -D warnings` | clean (frozen crates fail on the 7 lints above / their dep wall) |
| `cargo fmt -p <each non-frozen crate> -- --check` | exit 0 |
| `cargo fmt --all -- --check` | exit 1 — **256** diffs (223 vendor + 33 frozen), record-only |
| docs link check (exact CI snippet) | `OK: 180 markdown files, 0 broken relative links.` |
| `git diff --name-only efebe40..HEAD \| grep frozen` | empty |

## 4. Commits

| Commit | Finding | Summary |
|---|---|---|
| `bb1d920` | F-01 | job id `msrv-floor-1.97` → `msrv-floor-1-97` |
| `bb51eea` | F-03 | libm `members` pruned to vendored tree (vendor patch 7) |
| `85849c4` | F-03 | rustfmt first-party non-frozen crates (32 files) |
| `5243fd3` | F-04 | 5 documented `large_enum_variant` allows + F-04b comments in nexa-ast |
| `135bb7e` | F-04 ext | 22 clippy lints fixed across nexa-ui / nexa-codegen-c / nexa-build |
| `52f8f0b` | F-05 | link check excludes `vendor/**` |
| `0a3d1a3` | F-02 | Android cross-check targets active toolchain + diagnostics |
| `60dcceb` | F-08 | README, CONTRIBUTING, CHANGELOG, SECURITY, LICENSE, docs/testing, docs/guides |
| `a2655f1` | F-01 | MSRV job forces `RUSTUP_TOOLCHAIN=1.97.0` past the override |

## 5. Remaining items (honest)

1. **7 clippy lints in frozen crates** (table in F-04) — `BLOCKED` by the
   freeze; needs a narrow recorded exemption or the F-04b unfreeze. Until
   then the workspace `-D warnings` gate is red on frozen code only.
2. **256 `cargo fmt --all -- --check` diffs** (223 vendor + 33 frozen) —
   record-only by policy; the fmt gate stays red.
3. **OQ-1 (pinned 1.100.1) job red** on `Build, lint and test complete
   workspace` — attributable to the same recorded content; any
   channel-specific delta is an explicit **1.100.1 parity carry-over**
   (toolchain unavailable locally). Doc-tests on the pinned toolchain remain
   an observation gap (step not reachable past the lint gate).
4. **F-04b carry-over:** box the 5 large enum payloads when the freeze lifts;
   `Key::from_str` → trait form; `arrange_flow` signature regroup; consider
   reverting the 5 documented allows once Box-ed.
5. **Workflow-runner deprecation warnings** (Node 20 actions) — cosmetic,
   pre-existing; upgrading action majors is out of scope here.
6. **`gh workflow run` 403** — the token cannot dispatch `workflow_dispatch`
   events; push-triggered runs suffice for verification.

## 6. Phase 10 readiness (audit §7, post-hygiene)

Per `PROJECT_AUDIT.md` §7, Phase 10's gates were **PARTIALLY UNBLOCKED**:
host MVP/UI/runtime/samples are in scope and runnable; Android device scope
waits on OQ-3 and F-02. After this hygiene pass:

- **F-02 is now fixed and observed green** — the Android build+cross-check CI
  gate works; the remaining Android blocker is **OQ-3 (device/emulator
  execution)**, unchanged.
- CI validity is restored at the workflow/job level (F-01); the remaining red
  gates are the two record-only contents (F-03 fmt, F-04 frozen lints) which
  the freeze policy forces.
- Root documentation (F-08) satisfies contract §14.

**Verdict: Phase 10 remains PARTIALLY UNBLOCKED** — host-side Phase 10
definition/design work can start under the same honesty regime; the
device-evidence criterion stays blocked on OQ-3 (and on the frozen-lint
exemption if Phase 10 requires a green workspace `-D warnings` gate). No
Phase 10 work was started in this session, per instruction.

## 7. Final honest assessment

All six findings carry code/docs and commits; every claimed success is either
locally reproduced or API-observed (runs and jobs cited by id). Nothing was
greened by weakening a gate: the fmt/clippy residual red is the recorded,
frozen/vendor content itself. The audit's clippy evidence (4 errors) was
itself undercounted (5 enums; 21 further lints hidden behind the abort) —
this report's per-file map is the corrected inventory. The known Core debts
(9.5g-j, stale ADR-0017 flag) and OQ register are untouched and remain as
recorded in `PROJECT_AUDIT.md` §4 and `PHASE_09_CONSOLIDATED.md`.
