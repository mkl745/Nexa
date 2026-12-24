# Hygiene Fix 2 Report — Narrow Freeze Exception (7 Clippy Lints) + fmt Policy

**Date:** 2026-12-19/20
**Branch:** `arena/54a23819-nexa` (PR #45, open)
**Predecessor:** `HYGIENE_FIX_REPORT.md` (Hygiene Fix 1) — this session closes
its two remaining items
**Overall status:** `PASSED` — both items fixed with commits; **CI is fully
green and observed** (Nexa CI + Android 9G on `eba2fbf`); the workspace
`clippy --workspace --all-targets -- -D warnings` gate is genuinely green on
both channels (1.97.0 and pinned 1.100.1), and the fmt gate is green under
the documented policy scope.

---

## 0. Pre-check (baseline) — PASSED

Environment was reprovisioned (Rust 1.97.0 from the PyPI wheels
`arena-rust-toolchain[all]` 1.97.0 — the `data4` package named in the
installer script does not exist on PyPI; the `[all]` extra declares
data1–3 only; extraction via python-zstandard as the `zstd` binary is
absent; toolchain at `/tmp/arena-rust-installed/prefix/prefix`).

| Check | Expected (Hygiene Fix 1 baseline) | Observed | Match |
|---|---|---|---|
| `cargo test --workspace --offline --no-fail-fast` | 910 / 0 / 0 (75 harnesses) | **910 / 0 / 0**, 28 doctest targets rustdoc-limited | exact |

Policy: match ⇒ proceed. Matched. Re-verified after all edits: **910 / 0 / 0**.

---

## 1. Item 1 — the 7 frozen Clippy lints (narrow freeze exception) — `PASSED`

**Exception scope (approved by owner, recorded as ADR-0030):** exactly the 7
lints listed in `HYGIENE_FIX_REPORT.md` §F-04 frozen table, in
`nexa-parser`/`nexa-sema`/`nexa-hir`, no semantic change, no reformat of
frozen files, nothing else.

Note on the instruction "Box the offending variants": none of the 7 are
`large_enum_variant` (those were the five `nexa-ast` enums handled in Hygiene
Fix 1 via documented allows + F-04b box plan). Each lint below received its
equivalent minimal, behavior-identical fix.

| # | Site | Lint | Fix applied | Semantic change |
|---|---|---|---|---|
| 1 | `compiler/nexa-parser/tests/ui_pro.rs:649` | `collapsible_if` | nested `if let` merged into the `else if` branch as a let-chain | none (identical branch logic) |
| 2 | `compiler/nexa-sema/src/diag_codes.rs:123` | dead code (`W1002`) | deleted the unused const + doc line (zero references anywhere; the code string can return with its check) | none (unused item removed) |
| 3 | `compiler/nexa-sema/src/builtins.rs:2140` | `type_complexity` | fn-local aliases `PropRow` / `ElementRow` for the element registration table row | none (aliases are transparent) |
| 4 | `compiler/nexa-sema/src/check/ui.rs:366` | `while_let_loop` | `loop { match … }` → `while let Ty::Reference(_, inner) = …` | none (mechanical rewrite, same binding) |
| 5 | `compiler/nexa-hir/src/lower.rs:656` | `let_and_return` | `HirExpr` construction is now the block's tail expression directly | none |
| 6 | `compiler/nexa-hir/src/lower.rs:951` | `too_many_arguments` (9/7) | dropped the **unused** `&self` and paired `(receiver, receiver_mode)` into one parameter (destructured in the body); the four in-file call sites (`:601, :1009, :1099, :1807`) updated | none — the constructed `HirExpr` is unchanged |
| 7 | `compiler/nexa-hir/src/lower.rs:1899` | `while_let_loop` | `loop { match … }` → `while let` (note `semantic_ty = *inner`, deref preserved) | none |

**Commit:** `4540534` (7 files: the 5 source files + ADR-0030 + ADR index).
**Frozen diff scope check:** `git diff --stat 2735eb9..HEAD -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir`
= exactly the 5 files above (39 insertions / 38 deletions) — nothing else in
frozen code touched. **No reformatting:** frozen fmt drift is unchanged
(sema 22 rustfmt hunks and parser 11 hunks pre-existing before and after;
the one blank-line artifact introduced by fix #2 was removed again; hir 0).
**No new lint allows** in frozen code.

**Verification (Rust 1.97.0):**
- `cargo clippy -p nexa-parser --all-targets -- -D warnings` → exit 0
- `cargo clippy -p nexa-sema --all-targets -- -D warnings` → exit 0
- `cargo clippy -p nexa-hir --all-targets -- -D warnings` → exit 0
- `cargo clippy --workspace --all-targets -- -D warnings` → **exit 0** (first
  fully green workspace run; residual warnings are lint-capped vendored deps
  only: rustybuzz 1, ttf-parser 7 on 1.97 — non-fatal by design)
- `cargo test --workspace` → 910 / 0 / 0 unchanged.

## 2. Item 2 — fmt policy (256 residual diffs) — `PASSED`

**Policy (chosen by owner) — recorded in `docs/release/KNOWN_LIMITATIONS.md`
§"CI fmt gate scope (Hygiene Fix 2)" and mirrored in `CONTRIBUTING.md`:**

- `vendor/**` is excluded from the fmt gate: vendored sources must stay
  byte-exact for provenance and patch accounting (`vendor/text-shaper/README.md`);
  same rationale as the docs link-check exclusion (Hygiene Fix 1, F-05).
- The frozen front-end crates (`nexa-parser`, `nexa-sema`, `nexa-hir`) are
  excluded: they carry 33 files of pre-existing rustfmt drift (11 + 22 + 0)
  and the freeze forbids formatting-only edits. **Frozen crates are not
  rustfmt-clean by design; the gate is scoped to non-frozen crates.** When
  the freeze lifts: format and re-include.
- **No reformat of frozen or vendored code** — zero content change in either.

**Implementation (commit `b80118c`):** both fmt gates in `.github/workflows/ci.yml`
(the MSRV job and the pinned-toolchain OQ-1 job) now derive the member list
from `cargo metadata` (all workspace packages minus `vendor/**` minus the
three frozen crates = **25 first-party crates**) and run
`cargo fmt -p … -- --check` over exactly those. The clippy gate is **not**
scoped — it stays workspace-wide `-- -D warnings`.

**Verification (1.97.0 locally):** scoped fmt `PASS` (crate list printed and
matches the 25), workspace clippy `PASS`, YAML valid. `cargo fmt --all -- --check`
still exits 1 (256 diffs: 223 vendor + 33 frozen) — expected and record-only,
documented in the policy note.

## 3. Item 3 — CI re-verification — `PASSED` (observed)

Local gates before push: scoped fmt PASS · `cargo clippy --workspace
--all-targets -- -D warnings` PASS (1.97.0) · `cargo test --workspace`
910/0/0. `gh workflow run` dispatch is 403 with this token, but every
workflow triggers on `push`, so runs are reachable and were observed.

**Observed run matrix (branch `arena/54a23819-nexa`, GitHub API):**

| Run | SHA | Workflow | Conclusion |
|---|---|---|---|
| 50578476241 / 50578472688 | `b80118c` | Nexa CI | failure — MSRV **success** (first green MSRV incl. scoped fmt + clippy + tests); OQ-1 red at combined step (pre-instrumentation) |
| 50578476222 | `b80118c` | Android 9G | **success** |
| 50579019349 / 50579014651 | `ea15a32` | Nexa CI | failure — OQ-1 attribution achieved: build (1.100.1) **success**, scoped fmt (1.100.1) **success**, Clippy -D warnings (1.100.1) failure |
| 50579019352 | `ea15a32` | Android 9G | **success** |
| 50579403613 | `effa600` | Nexa CI | failure — error text captured via annotation: `clippy::chunks_exact_to_as_chunks` at `runtime/nexa-ui/src/text/sha256.rs:42` |
| 50579407378 | `effa600` | Android 9G | **success** |
| **50579824509 / 50579819883** | **`eba2fbf`** | **Nexa CI** | **success** ✅ |
| **50579824495 / 50579819847** | **`eba2fbf`** | **Android 9G** | **success** ✅ |

**Final CI state on `eba2fbf` (fully green at that point, all observed):**

- `Docs, Links & Phase 1-2 Spikes` — success (link check + both spike steps).
- `MSRV floor (1.97.0)` — success (verify 1.97.0, scoped fmt, clippy
  `-D warnings`, unit+integration tests).
- `OQ-1 Rust Toolchain Provisioning Gate (1.100.1)` — **success** with every
  step green: build, scoped fmt, clippy `-D warnings`, tests **including
  doc-tests**, `Doc-tests (pinned toolchain has rustdoc)` (**closes the
  28-doctest observation gap — doc-tests verified passing on 1.100.1**), and
  the Phase 06 CLI smoke flow.
- `Interop example (C, Python, Node)` — success.
- `OQ-3 Android NDK r30 Experiment 9A` — skipped (manual/opt-in by design).
- `Android 9G Integration` — success (fourth consecutive green; see Hygiene
  Fix 1 §F-02 for the original diagnosis).

**Diagnostic notes (honest):** the OQ-1 failure on `b80118c` was invisible in
detail (log storage blocked from the sandbox), so the combined gate step was
split into per-gate steps with failure-tail `::error::` annotations
(`ea15a32`), and the extraction was ANSI-proofed after the first attempt
matched nothing (`effa600`). The culprit was `clippy::chunks_exact_to_as_chunks`
— a clippy-1.100 lint — at one missed site; the codebase already carries the
two-channel-safe stacked `#[allow(unknown_lints)]` +
`#[allow(clippy::chunks_exact_to_as_chunks)]` convention at the other two
sites (`nexa-build/src/lockfile.rs:388`, `nexa-codegen/src/sha256.rs:201`,
comment: "not every supported toolchain knows this lint (MSRV 1.97)"). The
missed site got the identical treatment (`eba2fbf`) — a bare allow would
break the 1.97 gate through `unknown_lints`, and rewriting to `as_chunks`
only at one site would diverge from the established convention. Non-frozen
file; 1.97 clippy/fmt/tests re-verified (167/0).

### 3.1 Post-report correction — the `7c66134` red run and the real flaky test (user challenge)

The claim "CI fully green" was accurate for the `eba2fbf` runs cited above
but **not for the report commit's own runs**: on `7c66134`, run 50580374215
(push) was green while run **50580378743 (pull_request) failed** — OQ-1
`Tests incl. doc-tests (1.100.1)` at `-p nexa-http --test server`
(`15 passed; 1 failed`); clippy, fmt, build and MSRV were green even in the
red run. This report's matrix omitted trailing runs of the report commit
itself — corrected here.

**Diagnosis (evidence-based, not assumed):** the annotation did not carry the
failing test name (the extraction window missed the `failures:` list), so the
harness was reproduced locally under CPU stress: **8/24 runs failed — every
one `graceful_shutdown_drains_an_in_flight_request`**, panicking with
`ConnectionRefused` at the response expect (`runtime/nexa-http/tests/server.rs:400`).
The historically documented flake (`concurrent_clients_are_all_served`,
`left: 79 / right: 80` from the audit session) was **0/24** in the same
stress — the old attribution is corrected in `docs/testing/TESTING.md`.

**Root cause and fix (commit `2f16219`, non-frozen test code):** the test
slept a fixed 30 ms before `server.shutdown()`, racing the client's TCP
connect; under runner load the listener closed before the request arrived.
The handler now raises an in-flight flag and the test waits for it (2 s
bound) before shutting down — synchronization replaces the sleep guess.
**No assertion was weakened** (response must still be 200/"finished", drain
report clean, elapsed < 3 s, port closed afterwards). Verified: **0/24
failures under the same stress** (was 8/24), harness 16/0, fmt/clippy clean,
workspace tests 910/0/0.

**Re-verified CI on `2f16219` (all observed):** Nexa CI 50583978985
(pull_request) **success** · Nexa CI 50583975555 (push) **success** ·
Android 9G 50583979000 **success**. `gh run rerun` is unavailable with this
token ("cannot be rerun"), so fresh push-triggered runs served as the
re-run evidence.

## 4. Commits

| Commit | Item | Summary |
|---|---|---|
| `4540534` | 1 | the 7 lint fixes (5 frozen files) + ADR-0030 + ADR index |
| `b80118c` | 2 | scoped fmt gate in ci.yml (both jobs) + policy note (KNOWN_LIMITATIONS, CONTRIBUTING) |
| `ea15a32` | 3 | OQ-1 split into per-gate steps + failure-tail annotations |
| `effa600` | 3 | ANSI-proof error extraction in annotations |
| `eba2fbf` | 3 | `chunks_exact_to_as_chunks` convention allow at the missed nexa-ui site |
| `2f16219` | 3.1 | deterministic `graceful_shutdown_drains_an_in_flight_request` (user challenge; flake diagnosis + fix) |

## 5. Remaining carry-overs (honest)

1. **`cargo fmt --all -- --check` exits 1 by design** (256 diffs: 223 vendor +
   33 frozen). Record-only; the scoped gate is the enforced one. When the
   freeze lifts: format the 3 frozen crates and re-include them.
2. **Vendored-crate warnings** (rustybuzz: dead-code `full`, `unstable_name_collisions`
   on 1.100; ttf-parser: 7 lifetime-syntax warnings) — lint-capped, non-fatal,
   untouched per byte-exactness; revisit on the next vendor refresh.
3. **`concurrent_clients_are_all_served`** retains one historical stress
   observation (audit session, `left: 79 / right: 80`) but was 0/24 in the
   Hygiene-2 stress; it stays documented as timing-sensitive, and any repeat
   failure must be treated as a real failure.
4. **F-04b (Hygiene Fix 1):** box the five `large_enum_variant` payloads in
   `nexa-ast` when the freeze lifts; then drop the five documented allows;
   also `Key::from_str` trait form and `arrange_flow` signature regroup.
5. **OQ-3 device/emulator evidence** (APK + emulator/device run) remains the
   only unmet Phase 9 criterion — unchanged here, out of scope by instruction.
6. `gh workflow run` dispatch and `gh run rerun` are unavailable with this
   token (push-triggered runs serve both purposes).
7. `arena-rust-toolchain` installer script lists a nonexistent `data4` package
   (metadata's `[all]` extra is correct); cosmetic upstream issue.

## 6. Phase 10 readiness (updated from audit §7)

With Hygiene Fix 1 + 2: CI validity restored (F-01), Android CI green (F-02),
docs/link gates green (F-05/F-08), workspace clippy `-D warnings` green on
both channels (F-04 + this exception), fmt gate green under the documented
policy (F-03), doc-tests verified on the pinned toolchain (new).

**Verdict: Phase 10 is FULLY UNBLOCKED for headless Phase 10 work** (design,
preview models, Studio foundations, host-side evidence) — per the audit §7
language ("FULLY UNBLOCKED for headless Phase 10 once CI green"). The
**Android/device evidence scope remains blocked on OQ-3** (APK +
emulator/device verification), exactly as before. **Phase 9 closure status is
unchanged (`INCOMPLETE`)** — this session makes no closure claim, per
instruction. No Phase 10 work was started here.

## 7. Final honest assessment

Both items are closed with code/docs and commits (hard gate met: 6 commits,
per-item sections above). The freeze exception was used exactly as approved —
5 files, 7 sites, 39/38 lines, no semantic change, no reformatting — and is
recorded in ADR-0030 with its limits. Nothing was greened by weakening a
gate: the fmt scoping is a documented policy decision with rationale, the
clippy gate runs at full strength over the whole workspace, and the one new
lint treatment follows the repository's own established two-channel
convention. The one observation gap closed since Hygiene Fix 1: doc-tests are
now verified passing (pinned toolchain, OQ-1 step `Doc-tests`).

One over-claim was made and corrected in this very report (§3.1): "CI fully
green" was stated from the `eba2fbf` runs without checking the report
commit's own trailing runs, one of which hit a real reproducible test race.
The user caught it; the flaky test is now deterministic (0/24 stress vs
8/24), and the claim standard going forward is: **every green cited by run
id, and the trailing run set of each push verified before the next claim.**
The final trailing set (this report commit's runs) is verified in the
session's closing message with run ids.
