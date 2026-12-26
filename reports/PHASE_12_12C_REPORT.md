# Phase 12C Report — Build, Reproducibility, Supply-Chain and CI Release Gates

> **Document status:** Phase 12C execution record (2026-12-26), built
> incrementally — one section per step commit (Hard Gate rule 5).
> **Plan:** `docs/release/PHASE_12_PLAN.md` §5.2 (12C scope), §10 (gate),
> §11 (handoff from 12B) — normative.
> **Decisions:** `docs/release/PHASE_12_DECISIONS.md` (PD-6, PD-7 authorize
> the CI machinery and lockfile work; PD-1 keeps the RC source-only).
> **Phase 12 overall status:** `INCOMPLETE` (12D–12H not started).
> **12C primary status:** assigned in §1 (single status per Contract §15).

## 1. Status

**Phase 12C primary status: `PASSED_WITH_DOCUMENTED_LIMITATIONS`** (final
verdict restated in §10 once the CI evidence at the 12C head is recorded).
**Phase 12 overall: `INCOMPLETE`** — 12D, 12E, 12F, 12G, 12H have not
started; **no release candidate is declared** and no release action is
taken.

What 12C delivered (plan §5.2): a two-build hash-equal reproducibility
result on both toolchains with the prefix-map behaviour measured rather
than assumed; NFR-COR-03 output-identity evidence on `examples/` turned
into a regression test; the `Cargo.lock` normalization question closed by
verification with zero churn; every GitHub Actions reference SHA-pinned
with an enforcing gate and tests; exact tool pins for the supply-chain
job; SBOM/checksum determinism re-verified; and a credential scan of the
repository.

Documented limitations that prevent a plain `PASSED`:

1. **Independent rebuild (R3) is not available here** — no second host, so
   "reproducible" means *same-host, per-toolchain* and nothing more.
2. **`cargo audit` / `cargo deny` cannot run in this sandbox** (crates.io
   blocked, plan E12/E13); their evidence is the branch CI run only.
3. **No publication, signing or provenance** — PD-1/PD-6 boundary; no
   enabled release workflow exists.
4. **`BLOCKED-PD-3` and `BLOCKED-PD-9` remain** (owner sign-off on the
   security-disposition standard; devices/non-Linux runners). 12C neither
   needs nor touches them.

## 2. Scope actually executed, and the brief's scope note

**Plan §5.2 is normative for 12C, and it defines 12C as *Build,
reproducibility, supply-chain and CI release gates*** — not as a test
strategy or compiler-correctness audit. The session brief expected "Full
test strategy + Compiler correctness audit"; that is **not** what
`PHASE_12_PLAN.md` assigns:

| Workstream | Plan location | Running in |
|---|---|---|
| WS2 Full test strategy (fuzz, sanitizers at scale, platform, mobile) | §5.3 item 3, §5.4, §5.6 | **12D**, **12E-1**, **12G** |
| WS3 Compiler correctness (frozen front end, Core debts, determinism) | §5.4 (12E-1 evidence; 12E-2 blocked by PD-11) | **12E** |
| WS9/WS11 Build, reproducibility, artifacts, CI gates | §5.2 | **12C (this report)** |

12C executed plan §5.2 verbatim. The only correctness item inside 12C's
scope is the **NFR-COR-03 determinism check "on the existing `examples/`"**
(§5.2 item 1, second sentence), which was executed and turned into a
regression test (§5). No frozen parser/sema/HIR edit, no OQ resolution, no
new external dependency, no release declaration.

Deliberate non-actions:

- **`fuzz job`**: plan §7.3 R-7 lists "fuzz job" as a 12C item, while
  §5.2 (12C scope) does not, and §5.3 item 3 assigns the fuzz harness
  decision to **12D**. 12C did not invent a fuzz gate; the divergence is
  recorded in §9 and routed to 12D. No 12C gate depends on it.
- **MSRV/toolchain decision (plan §5.2 item 4)**: resolved by **PD-4** in
  12B (Wasmtime out of the RC; no toolchain floor change). 12C records the
  decision and makes no toolchain edit.

## 3. Baseline verification (preconditions)

Toolchains provisioned from PyPI wheels per
`docs/tooling/SANDBOX_RUST_SETUP.md` (1.97.0 `rustc 1.97.0 (2d8144b78
2026-07-07)` with rustfmt/clippy/lld; 1.100.1 `rustc 1.100.1 (20ddd0171
2026-11-25)` with rustdoc, `RUSTFLAGS` **and** `RUSTDOCFLAGS` linker
override). Start commit `15229c3` (merge of PR #48 = 12B head `d3041f9`
content), working tree clean.

| Command | Observed at 12C start | Expected from 12B §8 | Verdict |
|---|---|---|---|
| 1.97.0 `cargo test --workspace --lib --tests --offline --locked` | **1,234 passed / 0 failed / 123 suites** | 1,234/0/123 | exact match |
| 1.100.1 `cargo test --workspace --offline --locked` | **1,304 passed / 0 failed / 159 suites** | 1,304/0/159 | exact match |
| 1.100.1 `nexa*` subset (Phase 11 counting method) | **1,238 / 156** = 1,234 non-doc + 4 `nexa*` doctest passes (70 doctest passes total − 66 vendored in 3 suites) | 1,232/1,232+6 → consistent with +6 fmt tests added in 12B | reconciled |

No unexplained mismatch → no BLOCKED handoff. Sandbox profile `SB-2C4G`
(2 vCPU / ~3.9 GiB, PD-12), per-toolchain `CARGO_TARGET_DIR`s outside the
repository, `CARGO_INCREMENTAL=0`.

Frozen crates (`compiler/nexa-parser`, `compiler/nexa-sema`,
`compiler/nexa-hir`) are **unchanged** in 12C (verified in §10).

## 4. Findings and fixes — step 1: CI gate integrity (R-7)

### F-12C-1 — 24 mutable third-party action references in the CI workflows

**Found:** plan §5.2 requires that no third-party action be referenced by a
mutable tag; 12B had pinned `release-gates.yml` and every
`dtolnay/rust-toolchain` use but explicitly inventoried the remainder.
Measured at the 12C start commit: **24 mutable references** —
`actions/checkout@v4` (9: 5 in `ci.yml`, 4 in `android-9g.yml`),
`actions/setup-java@v4` (3), `actions/upload-artifact@v4` (4, all
`android-9g.yml`), `android-actions/setup-android@v3` (2),
`reactivecircus/android-emulator-runner@v2` (2),
`actions/download-artifact@v4` (2), `gradle/actions/setup-gradle@v4` (1),
`actions/setup-python@v5` (1). A mutable tag means the code that runs is
not determined by the commit under review, so a green or red result is not
reproducible — a genuine CI-gate defect, not cosmetics.

**Root cause:** tags are the documented default in the workflow files'
"Getting started" form; the repository had a pin *policy* (documented in
`REPRODUCIBLE_BUILDS.md` §7) but no *enforcement*, so the remaining tags
survived review.

**Fix:** every reference is pinned to the full commit SHA of the tag in use
at the time of the change (tag kept in a trailing comment), listed in
`docs/release/REPRODUCIBLE_BUILDS.md` §7.1. Annotated tags (`gradle/actions@v4`,
`reactivecircus/android-emulator-runner@v2`) were dereferenced to their
commit before pinning. The three workflows now contain **39 SHA-pinned references** in total
(the 24 from this step plus the 12B pins and the new gate job's own
checkout), with **0 mutable references** remaining.

**Regression test (fail-before / pass-after):** new
`.github/scripts/check_workflow_pinning.py` + `workflow-hygiene` job in
`release-gates.yml`, plus `.github/scripts/test_check_workflow_pinning.py`
(9 tests). Against the pre-fix workflows the gate reports **24 violations,
exit 1**; against the 12C tree **0 violations, 39 pinned references, exit
0**. The script fails closed: an unparsable/absent workflow directory, a
missing `permissions:` (top-level or per job), a `docker://` action without
a `sha256:` digest, or a `pull_request_target` trigger all exit non-zero.

### F-12C-2 — `cargo-audit` version was not pinned

**Found:** the `supply-chain` job installed `cargo-audit` at "latest
compatible", logging the version. `cargo-deny` was already exact-pinned
(0.22.3). Two runs of the same commit could therefore audit with different
tool versions — the advisory *database* is already time-dependent in CI, so
the tool version is the only part under repository control.

**Root cause:** 12B deferred the exact pin explicitly (its §11 item 2),
because the sandbox cannot query crates.io to choose a version.

**Fix:** `cargo install cargo-audit --version 0.23.0 --locked`, matching the
release the unpinned step resolved to on the green branch runs (0.23.0 is
the newest tag in `rustsec/rustsec`); a bump is now a reviewable diff. The
step still prints `cargo audit --version`, so the run records what actually
executed. **Verification is the branch CI run** (this sandbox cannot install
either tool — plan E12), recorded in §10.

### F-12C-3 — no secret scan existed for the repository content

**Found:** plan §5.2 requires "no secrets committed" as a gate, and no
recorded scan existed. **Fix/evidence:** repository-wide credential scan
(1,213 text files; private-key blocks, AWS/GitHub/Slack/npm/Google token
shapes, `key/secret/password/token = "…"` assignments): **5 candidate
matches, all intentional synthetic fixtures** (3 truncated PEM blocks in
agent redaction tests, 1 `local-test-signing-secret-v1` in a `nexa-pkg`
mirror-trust test, 1 report line quoting those tests). No `.env`, no
keystore/`*.jks`, no `id_rsa*`, no `secrets.*` context in any workflow.
Recorded in `docs/release/REPRODUCIBLE_BUILDS.md` §8. This is a
content scan, not a secret-scanning service, and history is not rewritten.

## 5. Findings and fixes — step 2: determinism evidence (plan §5.2 item 1)

### F-12C-4 — two-build hash equality holds; the prefix-map flags are a no-op

**Executed (plan §5.2 item 1):** six clean-target `--release --locked
--offline -p nexa` builds with `SOURCE_DATE_EPOCH=0`, `CARGO_INCREMENTAL=0`
and a fresh `CARGO_TARGET_DIR` per build.

| Toolchain | Remap flags | Build 1 | Build 2 | Result |
|---|---|---|---|---|
| 1.100.1 | yes | `958765603c7e…db2bc8` | `958765603c7e…db2bc8` | **match** |
| 1.100.1 | no | `958765603c7e…db2bc8` | `958765603c7e…db2bc8` | **match** |
| 1.97.0 | yes | `2156589d3a5c…d207fc` | `2156589d3a5c…d207fc` | **match** |

(Full digests in `docs/release/REPRODUCIBLE_BUILDS.md` §1.1.)

**Finding (behaviour recorded, not assumed):** the
`--remap-path-prefix` flags in the CI job do **not** change the hash —
with and without them the binary is bit-identical, and `strings -a` on a
no-remap binary contains **0** occurrences of the build directory and **0**
of the absolute workspace path. Root cause: the root `Cargo.toml` sets no
`[profile.*]` overrides, the release profile carries no DWARF (`readelf -S`
shows no `.debug_*`), and panic locations are stored workspace-relative
(`compiler/nexa/src/main.rs`). **Fix (documentation, not code):**
`REPRODUCIBLE_BUILDS.md` §1.2 previously implied the remap flags were what
prevents path leakage. It now states that they are a **defensive
invariant** (they matter only if a future profile enables debug info or
absolute `RUSTFLAGS`) and records the measured evidence. The flags are kept
— that is the honest, fail-safe choice, and the claim now matches the
measurement.

**Not claimed:** independent rebuild (R3). Two same-host builds are the
minimum evidence, not proof of cross-host reproducibility.

### F-12C-5 — no regression test enforced NFR-COR-03 byte-identity

**Found:** NFR-COR-03 requires byte-identical AST/HIR/MIR/C/NIDL output for
identical inputs. Before 12C the only byte-identity assertions in the tree
covered two preview surfaces (`cli_preview_runs_are_byte_identical…`,
`cli_preview_writes_svg_that_is_byte_identical…`); nothing compared the
compiler's own emitted surfaces across runs, working directories or output
directories. A future iteration-order or timestamp regression would have
shipped silently.

**Fix + evidence (the plan's "check on the existing `examples/`")**: a
two-sweep experiment over 15 committed sources (`examples/native/*.nx` 6,
`examples/language/*.nx` 8, `examples/language/modules/src/main.nx`) ×
{`tokens`, `parse`/AST, `--emit hir`, `--emit mir`, `--emit c`} plus
`nexa nidl gen` on `examples/interop/mathkit/mathkit.nidl`, run from two
different working directories into two different output directories with
`--no-cache --source-date-epoch 0`:

| Measure | Result |
|---|---|
| Checks executed | 76 |
| Passed | 72 |
| Pre-existing single-file-mode failures (not determinism) | 4 |
| Emitted files compared | 80 (71 compiler surfaces + 9 NIDL files) |
| Byte-identical | **80 / 80** |
| Differences | **0** |

**Regression test (new, fail-closed by construction):**
`compiler/nexa/tests/determinism_tests.rs` — 2 tests. They compare tokens,
AST, HIR, MIR, C11 and NIDL generation byte-for-byte between two runs from
*different* CWDs into *different* output dirs with `--no-cache` (so a cache
hit cannot make the comparison vacuous), assert every compared stream is
non-empty (so the equality cannot pass on empty input), and assert that no
build/output path leaks into any emitted surface. Locally green in the
12C head run (§7); no fail-before variant is possible for a *new* guard —
the fail-before evidence is the pre-test sweep, which shows the outputs
really are being compared byte-for-byte (80 files, non-empty).

**Observation (routed, not a 12C defect):** `examples/language/valid_core.nx`
fails `--emit hir|mir|c` in single-file mode (`E0105`, it references
`math::sum`) and `examples/language/async_examples.nx` fails `--emit c`;
both still emit `tokens`/`parse`. Their `tokens`/`parse` output was
compared and matched. Whether these examples should be labelled as
package-context-only belongs to the 12H onboarding pass ("every example
tested or labelled illustrative"); 12C does not change the examples.

### Notes on scope for this step

- The NIDL and C emissions embed the **source** path (`#line "<path>"` in
  C11, by design; `--no-line-directives` suppresses it). Byte identity is
  therefore stated for an identical source path — which NFR-COR-03 assumes
  — and is independent of CWD, output directory and build cache.
- No frozen crate was touched: the test lives in `compiler/nexa/tests/`,
  and `compiler/nexa-format`'s printer was not modified.

## 6. Findings and fixes — step 3: lockfile, SBOM, evidence roll-up

*(filled in by commit 3)*

## 7. Tests before → after

*(finalized in §10)*

## 8. Commits

*(finalized in §10)*

## 9. Preserved OPEN questions, deferred items and plan divergences

*(finalized in §10)*

## 10. Gates, limits and handoff

*(finalized in commit 3)*
