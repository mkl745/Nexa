# Reproducible Builds & Release Machinery

> **Document status:** Created in Phase 12B (2026-12-25) as PD-6/PD-7
> machinery setup; **12C (2026-12-26) added the measured evidence in
> §1.1–§1.3, §2.1, §4.1, §7.1 and §8.** **12H (2026-12-26) finalized the
> release-decision statement in §10 — nothing is published, nothing is
> signed, no tag exists, and the source-only RC decision itself lives in
> `reports/PHASE_12_REPORT.md`, not here.** Status: machinery defined and
> evidenced on one host; independent-rebuild verification (R3) remains
> unverified and unclaimed (`reports/PHASE_12_12C_REPORT.md`).
> **Related:** `docs/release/PHASE_12_DECISIONS.md` (PD-6, PD-7),
> `.github/workflows/release-gates.yml`, `deny.toml`,
> `.github/scripts/sbom_from_metadata.py`.

## 1. Reproducibility protocol (same-host two-build)

The `reproducibility` job in `release-gates.yml` builds `nexa`
(`--release --locked --offline`, Rust 1.100.1) **twice from clean target
directories** on one runner with:

- `SOURCE_DATE_EPOCH=0` (matches the `nexa doctor` default),
- `RUSTFLAGS="--remap-path-prefix=$GITHUB_WORKSPACE=. --remap-path-prefix=$RUNNER_TEMP=."`
  so the differing target/work paths cannot leak into the binary.

The job fails unless both SHA-256 hashes are identical. **Honest scope:**
a same-host repeat is *not* an independent rebuild (plan R3) — a second
builder on independent hardware remains unverifiable here and is never
claimed. Backend-0 determinism for compiler-emitted outputs (AST/HIR/MIR/C/
NIDL byte-identity, NFR-COR-03) is covered separately by §1.2's regression
test, not by this job.

### 1.1 Measured results (Phase 12C, 2026-12-26, profile `SB-2C4G`)

Four clean-target builds in the sandbox (`cargo build --release --locked
--offline -p nexa`, `SOURCE_DATE_EPOCH=0`, `CARGO_INCREMENTAL=0`, fresh
`CARGO_TARGET_DIR` per build, no shared artifacts):

| Toolchain | Remap flags | Build 1 SHA-256 | Build 2 SHA-256 | Result |
|---|---|---|---|---|
| 1.100.1 (CI parity) | yes (`--remap-path-prefix=<repo>=. --remap-path-prefix=/tmp=.`) | `958765603c7ef104bf3a58eace008762f206da30d950ea5297541436b4db2bc8` | `958765603c7ef104bf3a58eace008762f206da30d950ea5297541436b4db2bc8` | **match** |
| 1.100.1 (CI parity) | no | `958765603c7ef104bf3a58eace008762f206da30d950ea5297541436b4db2bc8` | `958765603c7ef104bf3a58eace008762f206da30d950ea5297541436b4db2bc8` | **match** |
| 1.97.0 (MSRV floor) | yes | `2156589d3a5c5e3ea8293dfec82e35b3f3600212c4978734ca431c084cd207fc` | `2156589d3a5c5e3ea8293dfec82e35b3f3600212c4978734ca431c084cd207fc` | **match** |

Artifact size: 17,582,208 bytes (1.100.1) / 17,960,768 bytes (1.97.0).
The two toolchains produce *different* binaries — that is expected and not a
reproducibility defect: NFR-COR-03 fixes the compiler version as an input.
Determinism is claimed **per toolchain, same host**; nothing here is
evidence for a cross-host rebuild.

### 1.2 Prefix-map / absolute-path behavior (measured, not assumed)

- **The remap flags are currently a no-op for this workspace.** Binaries
  built with and without `--remap-path-prefix` have the *same* SHA-256
  (§1.1 rows 1–2), and `strings -a` on a no-remap binary finds **0**
  occurrences of either the build directory (`/tmp/n1`) or the absolute
  workspace path (`/home/user/Nexa`).
- Reason: the root `Cargo.toml` sets no `[profile.*]` overrides, the release
  profile emits no DWARF (`readelf -S` shows no `.debug_*` sections), and
  panic locations are recorded workspace-relative (e.g.
  `compiler/nexa/src/main.rs`), not absolute.
- The remap flags stay in the CI job deliberately: they are a cheap
  invariant that keeps the hash stable if a future profile enables debug
  info, `--strip=none` with line tables, or `RUSTFLAGS` gain absolute
  paths. This document therefore records the flags as **defensive**, not
  as the cause of the match.
- Compiler-emitted **C11** embeds *source* paths in `#line` directives
  (absolute as passed on the command line; `--no-line-directives` omits
  them). Byte identity therefore holds for an identical source path and is
  independent of the working directory, the output directory and the build
  cache — verified by the sweep and the regression test in §1.3. No build or
  output directory path appears in tokens/AST/HIR/MIR/C output.

### 1.3 NFR-COR-03 output identity on `examples/` (Phase 12C sweep)

Two full sweeps of the committed examples were run from **different working
directories** into **different output directories**, with the build cache
bypassed (`nexa build --no-cache --source-date-epoch 0`), covering 15
sources (`examples/native/*.nx` 6, `examples/language/*.nx` 8,
`examples/language/modules/src/main.nx`) across `tokens`, `parse` (AST),
`--emit hir`, `--emit mir`, `--emit c`, plus `nexa nidl gen` on
`examples/interop/mathkit/mathkit.nidl`:

| Result | Count |
|---|---|
| Checks executed | 76 |
| Checks that passed | 72 |
| Pre-existing single-file-mode failures (not determinism defects) | 4 |
| Emitted files compared byte-for-byte | 80 (71 compiler surfaces + 9 NIDL files) |
| **Byte-identical** | **80 / 80** |
| Differences | **0** |

The 4 failures are inputs that need package/module context in single-file
mode — `examples/language/valid_core.nx` (`--emit hir|mir|c`; it references
`math::sum`, `E0105` invalid module reference) and
`examples/language/async_examples.nx` (`--emit c`). Both still produce
`tokens`/`parse` output, which was compared and matched. They are example
usage limits in single-file mode, not nondeterminism, and are unchanged by
12C.

This sweep is now a repeatable regression test:
`compiler/nexa/tests/determinism_tests.rs` (added in 12C, 2 tests) runs the
same comparison over three representative examples plus the NIDL contract
from different CWDs/output dirs with `--no-cache`, asserts non-empty output
(so the comparison cannot pass vacuously), and asserts that no build/output
path leaks into any emitted surface.

## 2. Artifact traceability (CI evidence only)

The `sbom-and-checksums` job uploads a CI-only artifact bundle:
`nexa` binary, `Cargo.lock`, `sbom.cdx.json`, `SHA256SUMS`, and
`build-info.txt` (source revision, rustc/cargo versions, epoch). The SBOM
is generated deterministically from `cargo metadata --locked --offline`
by `.github/scripts/sbom_from_metadata.py` (53 components at 12B —
workspace + vendored path deps, zero registry crates). This bundle is
**evidence for reviewers**, not a release artifact: under PD-1 the RC
publishes source only, with a checksum manifest for the source tag.

### 2.1 SBOM determinism re-verified (12C)

Two consecutive local runs of the SBOM script produce **byte-identical**
output (`cmp` clean): CycloneDX 1.5, 53 components,
`sha256 = e2689a3be5a92ac88a1aeca64b40541403e22d9a97b46bbb3f0670c83a2d0dc1`.
The document intentionally carries **no `serialNumber`**: a random UUID
would break byte-identity, and the SBOM's traceability comes from the
`build-info.txt` source revision + `SHA256SUMS` in the same bundle rather
than from a per-run identifier. Consumers that require `serialNumber`
must add it downstream (e.g. at attestation time), where reproducibility
is no longer the goal.

## 3. Supply-chain gate

`deny.toml` + the `supply-chain` job run `cargo audit` (RustSec DB) and
`cargo deny check advisories licenses sources bans`:

- **Sources:** registry/git sources are denied outright (current lockfile
  has 53 packages, 0 `source =` lines — verified 12B). Path/vendored deps
  only; any future registry source fails the gate until explicitly
  reviewed (see PD-7: no new crates.io deps without authorization).
- **Licenses:** allow-list `MIT`, `Apache-2.0`, `Zlib`,
  `Unicode-DFS-2016`, `Unicode-3.0` (derived from `cargo metadata` at
  12B), with `clarify` entries for the vendored deprecated
  `MIT/Apache-2.0` expressions.
- **Tool pinning (completed in 12C):** `cargo-deny` **0.22.3** and
  `cargo-audit` **0.23.0** are both exact-pinned in the workflow
  (`cargo install <tool> --version <x.y.z> --locked`); a version bump is a
  reviewable diff. 0.23.0 is the release the previously unpinned step
  resolved to on the green branch runs. Tools are installed only in CI —
  the offline sandbox cannot fetch them, and no tool dependency enters
  the workspace.
- **Advisory-DB reachability (plan E13):** the sandbox cannot reach the
  RustSec DB (`crates.io`/`github.com` release assets blocked); the DB is
  cloned **by the CI runner** on every `supply-chain` job. Local runs here
  are therefore not evidence for advisory freshness — only the workflow
  run is. Gate history and the two bounded ignores are in §3 of the 12C
  report.

## 4. Cargo.lock normalization (PD-7)

**12B verification outcome (2026-12-25):** regenerating the lockfile in a
scratch checkout (`git archive` → `cargo generate-lockfile --offline`)
under **both** Rust 1.97.0 and 1.100.1 produces a **byte-identical**
`Cargo.lock` to the committed file (53 packages, 0 registry sources;
diff = 0 lines both ways). The committed lock is therefore already the
deterministic output of both toolchains, and baseline `--locked` suites
on both toolchains pass against it — so **no lockfile churn was
committed** (inventing a diff would itself be non-deterministic noise).
The Phase 11 `version = 4` header difference versus the old base is a
cargo-version formatting artifact with zero package-content change.
Guard going forward: CI jobs build/test with `--locked`; any future
lockfile change must show an explained `(name, version, source)` diff —
normalization may never smuggle a dependency.

### 4.1 12C re-verification (R-5 closed, zero churn)

Repeated at the 12C start commit in a clean `git archive` checkout, deleting
the lock before each regeneration: **1.97.0 → 0-line diff, 1.100.1 →
0-line diff**, byte-identical to the committed file (53 `[[package]]`,
0 `source =` lines). The committed file has no `version = 4` header and
cargo does **not** rewrite one on regeneration under either toolchain, so
the header difference against the old base is the deterministic output of
the current toolchains rather than pending churn. Conclusion: R-5 is
**closed by verification**, PD-7 authorization consumed without a lockfile
edit — inventing a `version = 4` header would change bytes and buy nothing.
`--locked` builds and the full suites pass on both toolchains against this
exact file (`reports/PHASE_12_12C_REPORT.md` §2).

## 5. Sanitizer gate

The `sanitizers` job runs the `nexa-codegen-c` suites, whose harnesses
compile emitted C with `-fsanitize=address,undefined` (and leak where
supported) and execute them (`ASAN_OPTIONS=detect_leaks=1`). Known
exceptions are in-tree and explicit: process-lifetime UI-arena harnesses
disable LeakSanitizer by design (see `KNOWN_LIMITATIONS.md`); the 12E
evidence matrix inventories every harness. This job adds a named gate;
it does not invent new sanitizer coverage. 12C verified the job is green on
the 12C head; the ASan/UBSan matrix itself (clang, coverage per harness,
12E evidence) is unchanged and still 12E work — no sanitizer result is
claimed here that the run did not produce.

## 6. Release workflow design (not enabled)

For a future authorized release (post-12B), the intended design is:

1. Tag-triggered workflow with `permissions: contents: read` for build
   jobs; a separate signing/provenance job holding
   `id-token: write` + `attestations: write` (GitHub OIDC → Sigstore
   keyless / SLSA provenance via `actions/attest-build-provenance`,
   SHA-pinned), never reachable from forks or PRs.
2. Re-run §1–§3 gates at the tag; attach source-tag checksums + SBOM +
   provenance to the GitHub Release. Under PD-1 this publishes **source
   only**; binary publication needs fresh owner authorization.
3. Independent-rebuild verification by a second builder comparing
   SHA-256 before any “reproducible release” wording is used (R3).

No enabled publish/signing workflow exists in 12B, and none may be
enabled without explicit owner authorization (PD-6 boundary).

## 7. Action pinning policy

Third-party actions are pinned to full commit SHAs (tag recorded in a
trailing comment). At 12B: all `release-gates.yml` actions plus every
`dtolnay/rust-toolchain@master` use (previously a mutable ref) are
SHA-pinned. Remaining major-version tags in `ci.yml`/`android-9g.yml`
(`actions/checkout@v4` etc.) were inventoried as a 12C completion item.

### 7.1 12C completion: every workflow reference is SHA-pinned

All 39 external action references across `ci.yml`, `android-9g.yml` and
`release-gates.yml` are now pinned to full commit SHAs with the tag kept in
a trailing comment for review:

| Action | Pin | Replaces |
|---|---|---|
| `actions/checkout` | `11d5960a326750d5838078e36cf38b85af677262` | `@v4` (×14) |
| `actions/setup-python` | `a26af69be951a213d495a4c3e4e4022e16d87065` | `@v5` |
| `actions/setup-java` | `cf277c60eb25467037889841efdb72551f06f6c3` | `@v4` (×3) |
| `actions/upload-artifact` | `ea165f8d65b6e75b540449e92b4886f43607fa02` | `@v4` (×5) |
| `actions/download-artifact` | `d3f86a106a0bac45b974a628896c90dbdf5c8093` | `@v4` (×2) |
| `android-actions/setup-android` | `9fc6c4e9069bf8d3d10b2204b1fb8f6ef7065407` | `@v3` (×2) |
| `gradle/actions/setup-gradle` | `48b5f213c81028ace310571dc5ec0fbbca0b2947` | `@v4` |
| `reactivecircus/android-emulator-runner` | `a421e43855164a8197daf9d8d40fe71c6996bb0d` | `@v2` (×2) |
| `dtolnay/rust-toolchain` | `d915a31d3cb64096b97269d1c7dd6373c82e7d31` | `@master` (×9, 12B) |

Tags annotated `vN` are GitHub *annotated* tags (e.g. `gradle/actions@v4`,
`reactivecircus/android-emulator-runner@v2`); the table records the
**commit** the tag dereferenced to, which is what the workflow now
references.

This is enforced, not just documented: `.github/scripts/check_workflow_pinning.py`
fails if any `uses:` reference is not a 40-hex SHA (or a `sha256:` digest for
a container action), if a workflow declares no `permissions:` (top-level or
per job), or if `pull_request_target` appears. The `workflow-hygiene` job in
`release-gates.yml` runs it together with
`.github/scripts/test_check_workflow_pinning.py` (9 tests). Fail-before /
pass-after at the 12C change: **24 violations** against the pre-12C
workflows → **0 violations, 39 pinned references** after.

## 8. Secret scan (12C)

A repository-wide credential scan (1213 text files; private-key blocks, AWS
key IDs, GitHub/Slack/npm/Google token shapes, `key/secret/password/token =
"…"` assignments) found **5 candidate matches, all intentional synthetic
fixtures**: 3 truncated PEM blocks used by the agent redaction tests
(`compiler/nexa-agent/src/security.rs`, `tests/protocol_security.rs`,
`compiler/nexa/tests/agent_e2e_stdio.rs`), 1 `local-test-signing-secret-v1`
string in a `nexa-pkg` mirror-trust test, and 1 report line quoting those
tests. No real credential, no `.env`, no keystore/`*.jks`, no `id_rsa*`
file is present. No secret is referenced from any workflow: the release
gates use only the default `GITHUB_TOKEN` scope and no `secrets.*` context.
This is a repo-content scan, not a secret-scanning service; history rewriting
is neither performed nor implied.

## 9. What 12C does *not* establish

- No independent (second-host) rebuild: R3 stays open and unclaimed.
- No cross-platform reproducibility (Linux x86_64 host only; macOS/Windows
  remain `planned`, PD-9).
- No publication, signing, or provenance: no enabled release workflow, no
  `cosign`/OIDC identity, no tag, no release artifact.
- No advisory-freshness claim: RustSec DB access happens only in CI.
- No claim that the pinned actions were *audited*: pinning fixes the code
  under review; reading every pinned action's source is not part of 12C.

## 10. Phase 12H finalization statement (release decision input)

This section is the release-decision input for plan §7.1 **criterion 6
(artifacts traceable)** and **criterion 7 (reproducibility)**.

**Criterion 7 — reproducibility.** A two-build hash match at minimum is
*met at the stated scope*: same host, same toolchain, same binary, two
clean-target builds with an empty-ish delta, verified in 12C and re-checked
in the CI `reproducibility` job (green at the 12G head — Release Gates
`51969485027`/`51969492061`; green on every 12H push). **Independent
(second-host, R3) rebuild: NOT met, unverifiable in this environment
(plan E15), and therefore never claimed.** Backend-0 emission identity is
additionally guarded by `compiler/nexa/tests/determinism_tests.rs`.

**Criterion 6 — artifacts traceable.** Phase 12 publishes **no artifact**:

- No binary, no installer, no SBOM of a *release*, no provenance
  attestation exists for any release, because **no release has been
  published or tagged by Phase 12 (PD-1 source-only; PD-6 publication not
  authorized)**.
- The RC (if declared in `reports/PHASE_12_REPORT.md`) is a **source-only**
  release candidate: the release is the source tree at the declared commit
  SHA. Traceability for that source = `git rev-parse` of the tag/commit
  the owner chooses to name + the existing CI artifact bundle evidence
  (SHA256SUMS, build-info.txt with source revision, rustc/cargo versions,
  epoch, and the deterministic CycloneDX SBOM, retention 30 days) — all of
  which are *CI evidence*, produced on every push, reproducible from this
  file §1–§8.
- This statement satisfies criterion 6's "If no artifact is published,
  state that explicitly" — explicitly: **nothing is published; the
  checksum/SBOM/provenance trail for a release does not exist because no
  release exists; creating the tag and the release is an owner action
  outside Phase 12.**

**Honest residuals.** W11-G1/G2 (no benchmark trend gate; no standing
secret-scan job) are recorded in the 12H report §5.3; the same-host
scope limit remains for every reproducibility claim; `deny.toml` advisory
freshness is CI-only. The release workflow design in §6 stays **disabled**
until the owner authorizes it.
