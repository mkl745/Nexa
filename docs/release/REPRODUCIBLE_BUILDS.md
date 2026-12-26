# Reproducible Builds & Release Machinery

> **Document status:** Created in Phase 12B (2026-12-25) as PD-6/PD-7
> machinery setup; **12C (2026-12-26) completed action pinning + the
> secret scan (§7.1, §8) and is adding measured build/output evidence.**
> **Status: machinery defined; CI evidence from branch runs.** No binary
> is published (PD-1 source-only RC). Full evidence sign-off belongs to
> 12C/12H (`reports/PHASE_12_12C_REPORT.md`).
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
claimed. Backend-0 determinism for generated outputs (AST/HIR/MIR/C/NIDL
byte-identity, NFR-COR-03) is exercised by the existing test suites, not
by this job.

## 2. Artifact traceability (CI evidence only)

The `sbom-and-checksums` job uploads a CI-only artifact bundle:
`nexa` binary, `Cargo.lock`, `sbom.cdx.json`, `SHA256SUMS`, and
`build-info.txt` (source revision, rustc/cargo versions, epoch). The SBOM
is generated deterministically from `cargo metadata --locked --offline`
by `.github/scripts/sbom_from_metadata.py` (53 components at 12B —
workspace + vendored path deps, zero registry crates). This bundle is
**evidence for reviewers**, not a release artifact: under PD-1 the RC
publishes source only, with a checksum manifest for the source tag.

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
- **Tool pinning:** `cargo-deny` pinned (0.22.3); `cargo-audit` installed
  latest-compatible with its version logged (exact pin is a 12C task).
  Tools are installed only in CI — the offline sandbox cannot fetch them,
  and no tool dependency enters the workspace.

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
normalization may never smuggle a dependency (12C re-verifies).

## 5. Sanitizer gate

The `sanitizers` job runs the `nexa-codegen-c` suites, whose harnesses
compile emitted C with `-fsanitize=address,undefined` (and leak where
supported) and execute them (`ASAN_OPTIONS=detect_leaks=1`). Known
exceptions are in-tree and explicit: process-lifetime UI-arena harnesses
disable LeakSanitizer by design (see `KNOWN_LIMITATIONS.md`); the 12E
evidence matrix inventories every harness. This job adds a named gate;
it does not invent new sanitizer coverage.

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

