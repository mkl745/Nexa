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

*(filled in by the implementation commit)*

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
