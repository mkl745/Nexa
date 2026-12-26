# Reproducible Builds & Release Machinery

> **Document status:** Created in Phase 12B (2026-12-25) as PD-6/PD-7
> machinery setup. **Status: machinery defined; CI evidence from branch
> runs.** No binary is published (PD-1 source-only RC). Full evidence
> sign-off belongs to 12C/12H (`reports/PHASE_12_12B_REPORT.md` §6).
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
(`actions/checkout@v4` etc.) are inventoried as a 12C completion item —
this document does not claim they are pinned.
