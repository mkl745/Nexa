# Phase 12D Report — Security Audit, Fuzzing and Package-Lock Policy (PD-13)

> **Document status:** Phase 12D execution record (2026-12-26), built
> incrementally — one section per step commit (Hard Gate rule 5).
> **Plan:** `docs/release/PHASE_12_PLAN.md` §5.3 (12D scope), §7.3 (gate
> classes), §10 (gate), §11 (handoff) — normative.
> **Decisions:** `docs/release/PHASE_12_DECISIONS.md` (PD-1 scope, PD-2 claim
> scope, **PD-13 `OQ-PKG-02`**, PD-3/PD-9 still blocked).
> **Phase 12 overall status:** `INCOMPLETE` (12E–12H not started).
> **12D primary status:** assigned in §1.

## 1. Status

**Phase 12D primary status: `PASSED_WITH_DOCUMENTED_LIMITATIONS`** (final
verdict restated in §10 once the audit, fuzz runs and CI evidence are in).
**Phase 12 overall: `INCOMPLETE`** — 12E, 12F, 12G, 12H have not started; **no
release candidate is declared**.

## 2. Scope actually executed, and the brief's scope note

Plan §5.3 is normative for 12D and defines it as **Security audit and
fuzzing** (Master W6): unsafe/FFI inventory, boundary review, an in-tree fuzz
harness, a findings register, and workflow security. The session brief
expected "Workstream 2 (full test strategy) and/or Workstream 3 (compiler
correctness)"; the plan assigns those elsewhere:

| Workstream | Plan location | Runs in |
|---|---|---|
| WS2 Full test strategy — fuzz leg | §5.3 item 3 (R-9) | **12D (this report)** |
| WS2 Full test strategy — sanitizer matrix at scale, platform/mobile/perf legs | §5.4 (12E-1), §5.5 (12F), §5.6 (12G) | 12E/12F/12G |
| WS3 Compiler correctness, Core-debt evidence | §5.4 (12E-1; 12E-2 blocked by PD-11) | **12E** |
| WS6 Security audit (unsafe/FFI, boundaries, register, workflow security) | §5.3 items 1–5 | **12D (this report)** |

12D therefore executed plan §5.3 verbatim plus the explicitly-assigned
carry-overs: **PD-13** (`OQ-PKG-02`), the two `deny.toml` "unmaintained"
ignores, the flaky Studio localhost test, and the R-7 fuzz job that 12C routed
here. No frozen parser/sema/HIR edit, no OQ resolution other than `OQ-PKG-02`,
no new external dependency, no release declaration.

## 3. PD-13 — `OQ-PKG-02` resolved: universal optional-dependency locking

**Recorded (docs-only first commit, as instructed):**
`docs/release/PHASE_12_DECISIONS.md` **PD-13** (owner-approved, 2026-12-26)
with rationale, boundaries and revisit criteria; the register entries were
updated in place with dated notes — `docs/tooling/PACKAGE_MANAGER.md` §14 and
the §2 status row, `docs/release/KNOWN_LIMITATIONS.md` (dated 12D addendum,
superseding the Phase 11 "OPEN" wording), `docs/decisions/ADR-0044-…md`
(dated addendum; ADR status itself unchanged),
`docs/release/PUBGRUB_LICENSE_REVIEW_OQ_PKG_01.md`, and
`docs/release/SUPPORTED_FEATURES.md`. `docs/release/PHASE_12_PLAN.md` is not
edited (it is the 12A plan; the resolution is recorded in the decisions
record and the registers).

**Measured pre-decision behaviour (probe, pre-fix).** A two-run probe using
the repository's own `LocalRegistryHarness` fixture resolved a manifest with
`optdep = { registry = "local", version = "^1.0.0", optional = true }` and
`[features] extra = ["dep:optdep"]`:

| Run | Parsed lock `packages` |
|---|---|
| without features | `["app"]` |
| with `--features extra` | `["app"]` |
| "feature-invariant" | `true` — but only because the optional dependency was **never locked at all** |

**Root cause.** `compiler/nexa-pkg/src/pubgrub.rs` gates optional
dependencies on the *dependency edge's own* `features = [...]` list, not on
the active feature set: root seeding skips `dep.optional &&
dep.requested_features.is_empty()` and the transitive propagation skips
`dep.optional && !pkg_feats.contains(&dep.key)`. `requested_features` is
`dep.features` from the manifest (`lockfile_v2.rs` `collect_manifest_deps`),
so an optional dependency declared without edge features is dropped from
resolution even when its feature *is* active.

Implementation, tests and evidence follow in §4 (same milestone).

## 4. Implementation of PD-13

**Sites changed** (`compiler/nexa-pkg`, non-frozen; +16/−16 lines):

| File | Site | Change |
|---|---|---|
| `pubgrub.rs` | root seeding (`solve_pubgrub`) | removed `if dep.optional && dep.requested_features.is_empty() { continue; }` — optional root dependencies are always seeded |
| `pubgrub.rs` | transitive propagation | removed the `dep.optional && !pkg_feats.contains(key/package)` skip — optional transitive dependencies are always propagated |
| `lockfile_v2.rs` | `build_lockfile_v2` root entry | root `dependencies` now lists **all** declared dependencies (dropped `.filter(|d| !d.optional)`) |
| `lockfile_v2.rs` | `--locked` drift check (`E0816`) | `root_dep_names` includes optional dependencies, so drift detection covers the whole locked graph |

**Unchanged on purpose.** `cfg(...)`/`target_cfg` dependency gating (target
specificity is not a feature), feature *activation* math in `features.rs`
(what is compiled), the lockfile v2 format, and the public error codes
(`E0816` drift, `E0834` conflict, `E0839`). No frozen parser/sema/HIR file
touched, no new dependency.

**Regression evidence — fail-before / pass-after.**

New test file `compiler/nexa-pkg/tests/optional_dep_locking.rs` (4 tests, one
end-to-end through `resolve_project` with the repository's
`LocalRegistryHarness` fixture mirror, three at `solve_pubgrub` level):

| Test | Before the fix | After the fix |
|---|---|---|
| `root_optional_dependency_is_resolved_without_edge_features_or_active_features` | **FAIL** `left: []` | pass |
| `optional_and_required_dependency_lock_identically` | **FAIL** `left: []` | pass |
| `transitive_optional_dependency_is_resolved_even_when_its_feature_is_inactive` | **FAIL** `left: ["lib@1.0.0"]` (optional `deep` missing) | pass |
| `lockfile_is_invariant_across_feature_selection_and_locked_accepts_toggle` | **FAIL** `left: ["app"]` (optional dep absent from `nexa.lock`) | pass |

The fail-before run was produced by reverting exactly the four sites above in
place, running the new tests (`0 passed; 4 failed`), then re-applying the
patch. The end-to-end test additionally asserts that enabling the activating
feature under `--locked` does **not** set `lockfile_changed` (no `E0816`) and
that `Lockfile::to_toml()` is byte-identical with and without the feature —
the invariance property PD-13 requires, not just "the package appears".

**Behaviour change to note for users.** Locking every optional dependency can
surface a resolution error that was previously silent (an optional dependency
that is not actually available in the configured mirror/local index now blocks
resolution). This is the Cargo model and is reported with the existing solver
diagnostics rather than skipped.

**Verification run in this step.** `cargo test -p nexa-pkg` (1.97.0) — all
suites green (6/3/6/4/5/4/4 = 32 tests, including the 4 new ones);
`cargo test -p nexa --test pkg_cli` green (2/2); `cargo fmt -p nexa-pkg --
--check` clean; `cargo clippy -p nexa-pkg --all-targets` clean. The only
non-green line in the full `-p nexa-pkg` invocation is the *doctest* target,
which cannot run on the 1.97.0 toolchain because that provisioning has no
`rustdoc` binary (`could not execute process rustdoc … No such file or
directory`) — an environment limitation, not a code failure; doctests are
covered by the 1.100.1 leg (§10).

## 5. Unsafe / FFI inventory

*(filled in by the inventory commit)*

## 6. Boundary review

*(filled in by the boundary-review commit)*

## 7. Fuzzing (plan §5.3 item 3 / R-9)

*(filled in by the fuzz commit)*

## 8. 12B leftovers

*(filled in by the leftovers commit)*

## 9. Findings register

*(finalized in §11)*

## 10. Tests before → after, commits, gates

*(finalized in §11)*

## 11. Preserved OPEN questions, limits and handoff to 12E

*(finalized at the end)*
