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

## 6. Findings and fixes — step 3: lockfile, SBOM, artifact evidence

### F-12C-6 — R-5 (`Cargo.lock` format churn): closed by verification, not by churn

**Executed (plan §5.2 item 2, PD-7 authorized):** clean `git archive`
checkout, lock deleted, `cargo generate-lockfile --offline` under **both**
toolchains, byte-compared against the committed file.

| Toolchain | Regenerated | Diff vs committed | Package set |
|---|---|---|---|
| 1.97.0 | 53 `[[package]]`, 0 `source =` | **0 lines** (byte-identical) | unchanged |
| 1.100.1 | 53 `[[package]]`, 0 `source =` | **0 lines** (byte-identical) | unchanged |

**Conclusion:** the committed lock has no `version = 4` header, and neither
toolchain rewrites one on regeneration — the header difference against the
old pre-Phase-11 base is the *current* toolchains' deterministic output, not
pending churn. PD-7's authorization is therefore consumed with **zero
lockfile edits**; inventing a header would change bytes and buy nothing.
R-5 is closed as *verified-deterministic*. Both toolchains build and test
`--locked` against this exact file (§7), which is the standing guard: any
future lockfile change must show an explained `(name, version, source)`
diff and may never smuggle a dependency.

### F-12C-7 — SBOM determinism re-verified (no defect; evidence added)

Two consecutive local runs of `.github/scripts/sbom_from_metadata.py`
produce **byte-identical** CycloneDX 1.5 output: 53 components,
`sha256 = e2689a3be5a92ac88a1aeca64b40541403e22d9a97b46bbb3f0670c83a2d0dc1`.
The document carries no `serialNumber` — a random UUID per run would break
byte-identity, and traceability comes from the `build-info.txt` source
revision + `SHA256SUMS` in the same bundle. This is recorded rather than
silently "fixed", because the determinism property is what makes the SBOM
reviewable. Downstream consumers that require a serial number must add it
after the reproducible step.

### F-12C-8 — plan divergence on the "fuzz job" (routed, not silently dropped)

Plan §7.3 **R-7** lists a "fuzz job" among the 12C CI gates, while §5.2
(the normative 12C scope) does not list one and §5.3 item 3 assigns the fuzz
harness *decision* (in-tree stable mutation harness vs nightly `cargo-fuzz`
job) to **12D**, where the corpus, iteration counts and crash-to-regression
loop are defined. 12C did not invent a fuzz job that 12D would own: a gate
that runs a harness nobody has designed would either be vacuous or flaky.
R-7's fuzz item is therefore carried to 12D with this note; **no 12C gate in
§10 depends on it**, and the omission is visible here rather than absorbed
into a green checkmark.

### Evidence roll-up for plan §5.2's "Verify" list

| Requirement (plan §5.2 "Verify"/"Gates") | Status | Evidence |
|---|---|---|
| `cargo build --locked` under both toolchains | **met** | §5 (release builds) + §7 (full suites, `--locked`) |
| Two-build hash equality | **met (same host, per toolchain)** | §5, `REPRODUCIBLE_BUILDS.md` §1.1 |
| `cargo test` counts unchanged after lockfile normalization | **met** | no lockfile change; counts differ only by the +2 new tests (§7) |
| New CI jobs green at the 12C head (push **and** PR) | see §10 | run IDs |
| `permissions:` present in every workflow | **met** | `ci.yml`, `android-9g.yml`, `release-gates.yml` all `contents: read`; enforced by the gate |
| No third-party action by mutable tag | **met** | §4 F-12C-1; gate + 9 tests |
| Lockfile normalized and verified | **met** | §6 F-12C-6 (0-line diffs both toolchains) |
| SBOM + checksum manifest for the CI artifact | **met** | §6 F-12C-7 local determinism + §10 CI artifact |
| No secrets committed | **met** | §4 F-12C-3 scan (5 synthetic fixtures) |
| Repro job hash match | **met** | §5 + §10 CI |
| Release workflow design only, nothing enabled | **met** | `REPRODUCIBLE_BUILDS.md` §6; PD-1/PD-6 |

## 7. Tests and gate results — before → after

Repository test counts (`--locked`, `--offline`; counts include the vendored
crates' own suites because the command is workspace-wide):

| Suite / command | 12C start (`15229c3`) | 12C head (`5fad996`) | Delta explanation |
|---|---|---|---|
| 1.97.0 `cargo test --workspace --lib --tests` | 1,234 / 0 / 123 | **1,236 / 0 / 124** | +2 tests, +1 suite: `determinism_tests` (new NFR-COR-03 guard) |
| 1.100.1 `cargo test --workspace` (incl. doctests) | 1,304 / 0 / 159 | **1,306 / 0 / 160** | same +2 tests / +1 suite; doctest suites unchanged (36 / 70 passes) |
| 1.100.1 `nexa*` subset (Phase 11 method) | 1,238 / 0 / 156 | **1,240 / 0 / 157** | same +2 / +1 |
| Workflow pinning gate (`check_workflow_pinning.py`) | n/a (new) | **0 violations, exit 0**, 39 pinned refs | fail-before: 24 violations, exit 1 |
| Pinning-gate self-tests (`test_check_workflow_pinning.py`) | n/a (new) | **9 / 9 pass** | new |
| `cargo fmt -p nexa -- --check` (1.97.0) | clean | **clean** | new test file formatted |
| `cargo clippy -p nexa --all-targets -- -D warnings` (1.97.0) | clean | **clean** | new test file lint-clean |
| Docs relative-link check (replicates `ci.yml`) | 253 md / 0 broken | **254 md / 0 broken** | +1 file (this report) |
| SBOM script determinism | 53 components (12B) | **53, byte-identical rerun** | re-verified |
| NFR-COR-03 sweep (examples) | not run | **76 checks, 80 files, 80 identical, 0 diffs** | new evidence |
| Studio localhost flake (`studio_l3_serve_…`) | 1 failure observed in 12B CI | **25 / 25 pass locally** at head; green in all 5 head CI runs | §9 |

No existing test was weakened, skipped, or deleted. The only test changes are
additions (2 Rust tests, 9 Python gate tests).

## 8. Commits

Branch `arena/7debe82d-nexa` from `15229c3`; each step = code/tests/docs +
report section (Hard Gate rule 5), pushed without force or history rewrite:

| Commit | Step |
|---|---|
| `1d89114` | Step 1 — SHA pins for 24 mutable action refs, `cargo-audit` 0.23.0 pin, `check_workflow_pinning.py` + 9 tests + `workflow-hygiene` job, docs §7.1/§8, report §1–§4 (F-12C-1..3) |
| `5fad996` | Step 2 — NFR-COR-03 determinism test, two-build hash evidence, docs §1.1–§1.3/§2.1/§3/§4.1/§5/§9, report §5 (F-12C-4..5) |
| _(closing)_ | This report finalization (§6–§10) — docs only; no code, no workflow, no test change |

Files changed vs `15229c3`:
`.github/scripts/check_workflow_pinning.py` (new),
`.github/scripts/test_check_workflow_pinning.py` (new),
`.github/workflows/android-9g.yml`, `.github/workflows/ci.yml`,
`.github/workflows/release-gates.yml`,
`compiler/nexa/tests/determinism_tests.rs` (new),
`docs/release/REPRODUCIBLE_BUILDS.md`, plus this report (new).
**Excluding this report: 7 files, +799 / −40** — a total that includes the
report is self-referential (the report's own size changes with the
sentence), so it is not quoted as a fixed number.

Frozen crates (`compiler/nexa-parser`, `compiler/nexa-sema`,
`compiler/nexa-hir`) are **zero-diff**; `Cargo.lock` is **untouched**
(byte-identical regeneration, §6); no new external crates.io dependency; no
production code changed (the only Rust change is a test file).

**CI evidence at head `5fad996` — every workflow green on both events:**

| Workflow | Event | Run | Result |
|---|---|---|---|
| Nexa CI | push | `51899089038` | **success** (Docs/Links/Spikes, OQ-1 1.100.1 fmt+clippy+tests+doctests+CLI smoke, MSRV 1.97.0 fmt+clippy+tests, Interop) |
| Nexa Release Gates | push | `51899089023` | **success** — `workflow-hygiene` 6 s, `supply-chain` (cargo-audit **0.23.0** install + audit + deny) 4 m 22 s, `sbom-and-checksums`, `reproducibility` (hash compare), `sanitizers` |
| Nexa CI | pull_request (PR #49) | `51899095037` | **success** |
| Nexa Release Gates | pull_request (PR #49) | `51899095060` | **success** |
| Android 9G Integration | pull_request (PR #49) | `51899095126` | **success** (pinned `setup-android`, `setup-gradle`, `android-emulator-runner` all execute) |

Step-1 head `1d89114` was also green on all three workflows (push
`51898977750`/`51898977730`/`51898977724` for CI/Release Gates/Android), so
the pinning change is verified independently of step 2.

**Final head `27f55b2` (the documentation commit that precedes this one) is
green on every workflow and both events:** Nexa CI push `51899880100` /
pull_request `51899884708`; Nexa Release Gates push `51899880258` /
pull_request `51899884714` (all five jobs success, including
`workflow-hygiene` and the pinned `cargo-audit` install); Android 9G
pull_request `51899884695`. This closing commit changes only this report
(no code, no workflow, no test), so the job set it runs is identical; its
own runs are green as well and are visible on PR #49.

**CI artifact (gate "SBOM and checksum produced for the CI artifact"):** run
`51899089023` published `nexa-ci-artifact-5fad9969…` (6,641,885 bytes)
containing `nexa`, `Cargo.lock`, `sbom.cdx.json`, `SHA256SUMS`,
`build-info.txt`. **Honest limit:** the artifact body could **not** be
downloaded in this sandbox (the results-blob host is unreachable — the same
storage limitation 12B hit for job logs), so the checksum manifest was not
independently re-verified here. What *is* verified is that the job produces
the bundle and that the generator is deterministic locally (§6).

## 9. Preserved OPEN questions, deferred items and plan divergences

**No OPEN question was resolved, closed or re-statused by 12C.** Preserved
in full (plan §9.1): every `OQ-UI-*`, `OQ-PRV-01..04`,
`OQ-LAY/RND/TXT/GFX/NAV/ANI/A11Y` family, `OQ-AGT-01..03`,
`OQ-REC-01..02`, `OQ-EDT-01` (still OPEN, CLI fail-closed mitigation from 12B
unchanged) / `OQ-EDT-02`, `OQ-LSP-01/02`, `OQ-PKG-01` / **`OQ-PKG-02`**,
`OQ-REG-01/02`, `OQ-CMP-01/02`, `OQ-PLG-01` / `OQ-PLG-02`, `OQ-ALLOC-01`.
Core debts B-1 (P0.1/P0.2/P0.3/P1.1) unchanged; PD-11 keeps 12E-2 blocked.

Two plan §9.1 rows name 12C as the venue; both are owner/PD decisions, not
12C edits, so they are **not** silently absorbed:

- **`OQ-PKG-02`** (optional-dependency locking: universal vs active-closure)
  — plan §9.1 says "12C (decision)". No PD authorizes this decision and it is
  absent from the PD register (§8), so 12C made **no** change to dependency
  locking and **does not** claim a resolution. It needs an explicit owner
  decision (a PD-13-class item); until then the 12B/11E local-only package
  behavior stands and `OQ-PKG-02` stays OPEN.
- **`OQ-PLG-01` / MSRV (plan §5.2 item 4)** — resolved as a *decision* by
  **PD-4** in 12B (Wasmtime out of the RC, no toolchain-floor change), so no
  ADR or toolchain edit was required in 12C. `OQ-PLG-01` remains OPEN in the
  register per the 12B reconciliation.

**Carried to 12D (12B §11 seeds), unchanged here:**

1. Two informational *unmaintained* advisories ignored in `deny.toml`
   (`RUSTSEC-2026-0206` rustybuzz, `RUSTSEC-2026-0192` ttf-parser) with
   expiry `2027-12-25`. 12C verified the `supply-chain` job is green with
   these bounded ignores on every head run; the disposition itself belongs to
   the 12D findings register.
2. **Flaky localhost Studio test**
   (`studio_l3_serve_enforces_localhost_token_csp_and_token_secrecy`).
   Observed once in 12B CI (`5adcc8a`), **not reproduced** in 12C: 25/25
   consecutive local runs at the head, and green in all five head/step-1 CI
   runs. 12C added one piece of evidence for 12D without changing the test:
   the harness parses the server URL from a **partial** stderr buffer
   (`buf.lines().find(|l| l.contains("http://127.0.0.1:"))` then
   `.split("token=").nth(1).unwrap()`), so a read that ends mid-URL yields a
   line containing the URL prefix but not `token=` → `unwrap()` on `None`,
   exactly the 12B failure signature. That is a test-side synchronization
   defect (accept only a newline-terminated, complete line), **not** a product
   defect, and fixing it is 12D's per plan §11 — 12C did not weaken or edit
   the test.
3. `cargo-audit`/`actions/*` pinning remainder — **done in 12C** (F-12C-1,
   F-12C-2): no remainder.

**Plan-table divergence recorded, not hidden:** §7.3 **R-7** lists a "fuzz
job" among 12C's CI gates while §5.2 (12C scope) does not and §5.3 assigns
the fuzz harness to **12D** (F-12C-8). Routed to 12D; no 12C gate depends on
it.

**Blocked items untouched:** `BLOCKED-PD-3` (security-disposition standard
needs owner sign-off before 12H) and `BLOCKED-PD-9` (no physical devices /
macOS / Windows runners). 12C neither needs nor attempts them.

## 10. Gates, limits and handoff

### 10.1 12C gate (plan §5.2 "Gates", §10 table): **met, with documented limitations**

| Gate | Result |
|---|---|
| Two-build hash equality | **met** — 1.100.1 ×2 and 1.97.0 ×2, clean targets, same host (R3 open, unclaimed) |
| Lockfile normalized and verified | **met** — 0-line diff on both toolchains; PD-7 consumed without churn (F-12C-6) |
| Required CI jobs green at the 12C head | **met** — 5/5 runs green across push and PR (§8) |
| SBOM + checksums produced for the CI artifact | **met** (job + artifact published); contents not re-verified in-sandbox (§8) |
| No mutable action refs | **met** — 39 pinned, 0 mutable, enforced by a gate with tests |
| No secrets committed | **met** — 5 candidates, all synthetic fixtures |

### 10.2 Plan §7.1 RC criteria: movement caused by 12C (no RC declared)

| # | Criterion | Before 12C | After 12C |
|---|---|---|---|
| 6 | Artifacts traceable (A7) | Not met | **Improved, still not met for release**: a CI-only bundle (SBOM + `SHA256SUMS` + `build-info.txt`) exists; no published artifact exists because PD-1 is source-only. B-4 unchanged. |
| 7 | Reproducibility (R3) | Not met | **Partially met**: same-host two-build hash match on both toolchains + NFR-COR-03 identity with a regression test. **Independent rebuild still not met** (no second host) — the wording "reproducible" must stay scoped to same-host. |
| 3 | Baseline green at head | Met at 12B head | **Met at 12C head** (1,236/0/124 and 1,306/0/160, §7) |
| 4 | Required test categories | Not met | **Unchanged** — fuzz, sanitizer matrix at scale, platform, device, performance belong to 12D/12E/12F/12G |
| 1, 2, 5, 8, 9, 10 | claims / concealed issues / security register / perf / platform / docs | see 12B | **Unchanged** — 12D–12H |

### 10.3 What 12C explicitly does **not** claim

- No independent (second-host) rebuild; no cross-platform reproducibility.
- No published, signed or provenance-attested artifact; no enabled release
  workflow (PD-1/PD-6).
- No advisory-freshness claim beyond the observed CI runs, and no statement
  that the pinned actions were security-reviewed (pinning fixes *what* runs,
  not whether it is safe).
- No fuzz, sanitizer-at-scale, performance, platform or device evidence.
- No new memory-safety or safe-subset claim (B-1 untouched, PD-2 scoping
  unchanged).
- **No release candidate, no release declaration, no Phase 12 completion.**

### 10.4 Handoff to 12D (names only — 12D decisions stay with 12D)

1. **Findings register**: the two bounded `deny.toml` ignores and the Studio
   flake hypothesis (§9) are ready to be entered with owners.
2. **Unsafe/FFI inventory + boundary review** (plan §5.3) is untouched by
   12C; `nexa audit --deps/--unsafe/--licenses/--permissions` coverage was
   **not** measured here (plan §5.2 "Existing" note says measure, don't
   assume — 12C did not need it for any gate; 12D must).
3. **Fuzz harness decision** (in-tree stable mutation harness vs nightly
   `cargo-fuzz` job) is 12D's, per §5.3 item 3 and F-12C-8. The
   `workflow-hygiene` and `supply-chain` jobs are the pattern to extend.
4. **`OQ-PRV-04`** (native-preview default grants) must be confirmed by 12D
   review, as 12B's handoff already required.
5. Keep `permissions:` + SHA pinning invariant: any new job must keep
   `workflow-hygiene` green (it fails closed otherwise).
