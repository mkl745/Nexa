# Phase 12 Owner Decisions (PD-1 … PD-14)

> **Document status:** Phase 12B decision record (2026-12-25), extended in
> Phase 12D (2026-12-26) with **PD-13** (`OQ-PKG-02`) and in Phase 12E
> (2026-12-26) with **PD-14** (`F-12D-04` kept at Medium). Records the owner
> decisions for every planning decision `PD-n` in
> `docs/release/PHASE_12_PLAN.md` §8 plus the post-plan decisions PD-13/PD-14,
> with rationale and revisit criteria.
> **Phase 12H addendum (2026-12-26):** **PD-3 is SIGNED** (release owner,
> Phase 12H session) — see "PD-3 Addendum (Phase 12H, 2026-12-26): PD-3
> signed" at the end of this document. `BLOCKED-PD-3` is closed; the
> interim principle in the original PD-3 section is superseded by the
> signed standard, which is now the governing record. The original PD-3
> text is retained unchanged below (amendment rule at the foot of this
> document); only this pointer, the summary-table row and the original
> section's title line were annotated, none of it silently.
> **Normative basis:** `docs/release/PHASE_12_PLAN.md` (§5.1 12B scope, §7
> gate classes, §8 PD register), `docs/NEXA_MASTER_PROMPTS.md` Phase 12,
> Contract Part I.
> **Report:** `reports/PHASE_12_12B_REPORT.md`; 12H sign-off recorded in
> `reports/PHASE_12_12H_REPORT.md`.
> **Release claim:** **none declared by this document.** PD-1 scopes a
> source-only release candidate; the release decision itself is recorded
> in `reports/PHASE_12_REPORT.md` (Phase 12 closure), not here.

## Numbering map

Plan §8 numbering (`PD-1` … `PD-12`) is canonical in this record. The 12B
session brief grouped three plan decisions into its own “PD-5” (CI, lockfile,
`nexa fmt`) and numbered Wasmtime/LLVM as its PD-3/PD-4. Mapping:

| Session-brief item | Plan §8 item recorded here |
|---|---|
| PD-1 RC scope | PD-1 |
| PD-2 memory-safety claim | PD-2 |
| PD-3 Wasmtime | PD-4 |
| PD-4 LLVM backend | PD-5 (LLVM part) |
| PD-5 CI / Cargo.lock / `nexa fmt` | PD-6 + PD-7 + PD-10 |

PD-13 is **post-plan** (recorded 2026-12-26 in 12D); it is not in plan §8,
which stops at PD-12. PD-14 (also post-plan, recorded 2026-12-26 in 12E) is
the owner's severity review of the 12D finding F-12D-04.

Authority vocabulary: **owner-approved** = direction explicitly approved by
the release owner for 12B; **principle-applied** = engineering-normative
decision taken under the standing principles (honest scope over grand
claims; source-only where binary distribution needs unbuilt machinery;
fenced Core debts stay documented limitations; no unverified claims);
**BLOCKED-PD-n** = genuinely needs owner sign-off or external resources and
is carried open without blocking 12B.

## Summary

| ID | Decision (short) | Authority |
|---|---|---|
| PD-1 | Source-only RC; scope, in/out lists in §PD-1 | owner-approved |
| PD-2 | Claim “ownership/borrowing checked safe-subset”; fenced Core debts are explicit non-claims | owner-approved |
| PD-3 | Security-disposition standard | **SIGNED (12H, 2026-12-26)** — owner-approved disposition standard; supersedes `BLOCKED-PD-3` and the 12B interim principle (see PD-3 Addendum below) |
| PD-4 | Wasmtime/WASI stays out of the RC; `E0846` fail-closed retained; MSRV floor unchanged | owner-approved |
| PD-5 | LLVM backend **not** in Phase 12; Backend-0 (C11) is the RC backend; ROADMAP corrected | owner-approved |
| PD-6 | CI release machinery authorized (definitions + hardening); publication/signing not authorized | owner-approved |
| PD-7 | `Cargo.lock` normalization authorized (workspace-only; no new registry deps) | owner-approved |
| PD-8 | No ADR renumbering in 12B; historical count gaps recorded, not invented | principle-applied |
| PD-9 | Physical devices / macOS / Windows runners | **BLOCKED-PD-9** (unavailable; claims removed by default) |
| PD-10 | `nexa fmt` comment loss reclassified **High / RC-BLOCKER**; 12B fix is fail-closed refusal | owner-approved |
| PD-11 | No frozen-stage freeze-lift in 12B; 12E-2 stays blocked | owner constraint + principle-applied |
| PD-12 | Labelled sandbox profile acceptable for reproducibility-only benchmarks; no `HW-DEV-STD` substitution | principle-applied |
| PD-13 | `OQ-PKG-02` **resolved**: `nexa.lock` locks *all* optional dependencies unconditionally (Cargo model); lockfile invariant across feature selection | owner-approved (12D) |
| PD-14 | F-12D-04 (frozen-parser nesting depth) **kept at Medium**; parser stays frozen under PD-11; 12D keeps `PASSED_WITH_DOCUMENTED_LIMITATIONS`; crash-behaviour premise corrected to the measured abort | owner-approved (12E) |

---

## PD-1 — RC scope: source-only release candidate

**Decision.** The RC is a **source-only** release: no signed or unsigned
binary artifacts are published; users build from source at a recorded
revision. Scope:

- **In scope:** Nexa Language Core (Compact + Pro); Backend-0 (C11);
  `nxr-core` + `nxr-server` + `nxr-mobile` (Android pixel renderer verified
  on CI emulators via Canvas); HTTP + SQLite + async (thread-per-connection
  per ADR-0018/0019); C ABI interop; CLI; LSP L1+L2; agent serve (read +
  write methods); NACR; package manager; Studio (headless); TUI/SVG/
  screenshot/Web viewers.
- **Out of scope:** iOS/desktop/web native renderers; public registry;
  Wasmtime/WASI 0.3 execution; LLVM/Cranelift backends; physical-device
  Android verification.

**Rationale.** Binary distribution needs signing, provenance, SBOM, and
independent-rebuild machinery that does not exist yet (plan §2 WS9, B-4).
Source-only keeps every RC claim within freshly verifiable evidence
(baseline suites, CI emulator runs) and avoids publishing artifacts the
project cannot yet sign or reproduce independently.

**Consequences.** `docs/release/SUPPORTED_FEATURES.md` and
`docs/release/COMPATIBILITY_MATRIX.md` encode exactly this scope at 12B
(and are refreshed with run evidence by 12G/12H). B-4 (plan §7.3) clears
only as “source tag + checksums, no binary artifact”.
**Revisit when:** release machinery exists end-to-end (12C definitions plus
12H evidence) *and* the owner explicitly authorizes binary publication.

## PD-2 — Memory-safety claim wording

**Decision.** The RC may claim an **ownership/borrowing checked
safe-subset**, with an explicit non-claim: the fenced Core debts — enum
match ownership (P0.1), owned event transfer (P0.2), one-shot closure
environments (P0.3), partial-move drop state (P1.1), and the retained
`E0920` gates (interior-mutability/recursive-enum State) — remain fenced
and are **not** covered by any Rust-equivalent full memory-safety
guarantee until closed with sanitizer and exact-drop evidence. Scope is
recorded in `docs/specification/SECURITY_MODEL.md` (new §7) and
`docs/release/KNOWN_LIMITATIONS.md`.

**Rationale.** NFR-COR-04 requires the safe subset to be free of
double-free *verified with ASan/UBSan in CI*. The narrow-slice ADRs
(0034–0040) do not establish universal closure (plan B-1). A scoped claim
plus named non-claims is the strongest statement the evidence supports.

**Consequences.** No document may upgrade this wording to “memory-safe
language” (unqualified) for the RC. Any future upgrade needs 12E-2
evidence per debt.
**Revisit when:** each named debt is closed with regression + sanitizer
evidence under a PD-11 freeze-lift, or a narrower debt list is evidenced.

## PD-3 — Security-disposition standard (BLOCKED-PD-3; superseded 2026-12-26)

> **Status: SUPERSEDED 2026-12-26.** The release owner signed the
> disposition standard in Phase 12H; see "PD-3 Addendum (Phase 12H,
> 2026-12-26): PD-3 signed" at the end of this document. The text below is
> the historical 12B record, preserved unedited apart from this annotation.

**Decision.** **BLOCKED-PD-3.** The choice between Master wording
(“findings have owners and dispositions”) and ROADMAP wording (“all
security P0/P1 findings closed”) is a release-owner security sign-off and
is not adjudicated in 12B. **Interim principle** used to scaffold the 12B
register/machinery docs: *no Critical finding may remain open at an RC
declaration; every High finding is either fixed with a regression test or
carries a named-owner accepted disposition with next action; no silent
acceptance* (this matches the strict reading of both wordings for Critical
items and is recorded here so 12D has a working standard).

**Rationale.** Accepting residual High risk is an owner accountability
decision, not an engineering-normative default; but leaving the standard
wholly undefined would block 12D register design. The interim standard is
stricter than either source text for Criticals, so using it now cannot
weaken a future owner decision.

**Revisit when:** the release owner signs the disposition standard at or
before 12H. Until then, §7.1 criterion 5 stays **not met** by construction.

## PD-4 — Wasmtime / WASI packaging

**Decision.** Wasmtime stays **out of the RC**. The latest Wasmtime
requires Rust 1.98, above Nexa’s 1.97 MSRV floor; raising the floor for an
optional plugin engine is not accepted for the RC. `ReferenceCoreWasmSandbox`
(Core Wasm 1.0 subset) plus `E0846` fail-closed for WASI 0.3 remain the
documented boundary (`wasmtime_runtime_available: false`). No new ADR is
created in 12B; the feasibility record
(`docs/release/WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md`) stands.

**Rationale.** Plan L-1/B-6: only the reference sandbox is implemented.
Shipping an execution claim without an audited engine, MSRV decision, and
license/vendoring review would be an unverified claim.

**Revisit when:** a dedicated engine-packaging ADR (MSRV, license,
vendoring, sandbox escape tests) is opened post-RC.

## PD-5 — Phase 12 scope vs ROADMAP LLVM line

**Decision.** The LLVM release backend (`nexa-codegen-llvm`, LTO/PGO/DWARF)
is **not in Phase 12 scope**. Backend-0 (C11) is the RC backend. The
ROADMAP Phase 12 row was aspirational and is corrected (docs-only) to state
LLVM is post-RC. The SLSA/Sigstore pipeline named in the same ROADMAP row
is treated as 12C *design* machinery (PD-6), not a 12B publication activity.

**Rationale.** Master Phase 12 does not list LLVM; no LLVM SDK exists in
the release environment (plan E8). Treating an aspirational roadmap line
as scope would misstate the RC backend and divert 12C–12H evidence work.

**Revisit when:** an LLVM SDK is available in release CI and a backend ADR
authorizes the workstream (post-RC).

## PD-6 — CI / release-machinery authorization

**Decision.** **Authorized** for 12B/12C: new workflow definitions
(supply-chain audit/deny, SBOM + checksum manifest, sanitizer job,
reproducibility check, release-workflow *design*), least-privilege
`permissions:` hardening (`android-9g.yml`), and SHA-pinning of third-party
actions, with no secrets in repository files or logs. Manual dispatch of
the Android emulator workflow at the RC head is authorized as a 12G action.
**Not authorized:** enabling artifact publication or production-identity
signing, adding secret material, or requiring new crates.io dependencies in
the workspace (CI tool installation only, pinned).

**Rationale.** Plan R-7/B-4 evidence cannot exist without definitions
running in CI; none of the authorized items publishes anything or weakens
existing gates. Tool availability inside the offline sandbox is
unverifiable (plan E12/E13), so sandbox-side verification is limited to
syntax/config review plus observed branch CI runs.

**Revisit when:** 12C execution evidence exists; publication/signing needs
a separate explicit authorization.

## PD-7 — Cargo.lock normalization

**Decision.** **Authorized.** Normalize `Cargo.lock` deterministically
(workspace/path and vendored deps only — currently 53 packages, 0
registry-sourced), prove no package name/version/source changed, and
verify `--locked` under both 1.97.0 and 1.100.1. No new external
crates.io dependencies may be introduced by this work.

**Rationale.** Phase 11 §13 records format churn (base `version = 4`
header dropped, dependency qualification changed) with no package change.
A deterministic lock is a prerequisite for reproducible-build and
supply-chain claims (plan R-5).

**Revisit when:** normalization is verified in 12C; any future lock change
must again show a package-set diff of exactly zero unexplained entries.

## PD-8 — Duplicate ADR-0035 and historical count gaps

**Decision.** **No renumbering in 12B.** Both `ADR-0035` files
(`…-core-owned-event-transfer.md`, `…-native-pixel-renderer-workstream.md`)
keep their filenames; citations in 12B+ must use the full filename to
disambiguate. Renumbering would rewrite citations across specs, reports,
and code comments for no behavioral gain and is an ADR-governance change,
not a silent edit. Historical counts: a repo-wide search found **no
original test logs** for 11E/11F. The 11E exact final workspace total is
recorded as an **unrecoverable historical gap** (11E report states only
“0 failures”); the 11F ledger delta (`24ca95e`: 1,178/112 → 1,205/117) is
internally explained by 11F’s own +27-tests/+5-suites attribution and is
preserved as recorded. No count is inferred or fabricated.

**Rationale.** Honest history beats tidy history: fabricated backfill would
corrupt the evidence chain the release depends on.

**Revisit when:** original logs surface, or an ADR-governance decision
authorizes renumbering with a citation migration.

## PD-9 — Physical devices and non-Linux runners (BLOCKED-PD-9)

**Decision.** **BLOCKED-PD-9 (factual).** No physical Android device
(HW-MOB-LOW or mid/high), macOS runner, Windows runner, or iOS
simulator/device is available to Phase 12 as provisioned. Defaults apply:
those platforms stay `planned`/`experimental` exactly as `nexa targets`
states; emulator evidence is labelled emulator-only; no low-resource,
TalkBack, RTL-on-device, or cross-host parity claim is made (plan B-5).

**Rationale.** Master W8 forbids substituting desktop results for device
results. Availability is a provisioning fact the owner must supply; it
cannot be decided by principle.

**Revisit when:** the owner provisions named hardware/runners with
recorded profiles; 12F/12G then measure under those labels.

## PD-10 — `nexa fmt` comment deletion: severity and approach

**Decision.** Severity is **High / RC-BLOCKER** (reclassified from the
Phase 11 “Medium”): `nexa fmt <file>` exits 0 silently while deleting every
comment — silent data loss in a user-facing command (plan B-2, Contract
§13 source preservation). **Approach for 12B: fail-closed.** Whole-file
`nexa fmt` refuses (non-zero exit, file untouched) whenever the input
contains comments, in all modes (in-place, `--check`, `--stdout`). The 11D
`nexa-edit::format_affected_region` infrastructure is **not** adopted as
the whole-file formatter because it is a trivia-preserving *region
whitespace* normalizer: it does not canonicalize AST printing or perform
surface conversion, so routing whole-file `fmt` through it would silently
change the command’s contract. A comment-preserving whole-file formatter
remains future work; **`OQ-EDT-01` stays OPEN** (mitigated, not resolved).

**Rationale.** Fail-closed never destroys user source and keeps the
documented `nexa fmt` contract honest for comment-free files, which format
exactly as before. Localized LSP/agent formatting already preserves
comments (ADR-0042) and is unaffected.

**Revisit when:** `nexa-format` gains trivia preservation (separate
decision; ADR-0042 scope), at which point the refusal lifts behind
100%-comment-conservation tests.

## PD-11 — Frozen front-end freeze-lift

**Decision.** **Not authorized in 12B.** `compiler/nexa-parser`,
`compiler/nexa-sema`, and `compiler/nexa-hir` stay byte-untouched; no
Core-debt fix requiring frozen-stage edits starts in 12B. 12E-2 therefore
remains blocked on a separate freeze-lift/ADR authorization (ADR-0034
step 0), and B-1 stays as classified in the plan.

**Rationale.** The freeze is the control that keeps 11D/Phase-12 evidence
comparable; lifting it is a per-change ADR decision with sanitizer and
exact-drop evidence, not a milestone-level blanket permission.

**Revisit when:** a specific cross-stage allowlist ADR is accepted for a
specific 12E-2 fix.

## PD-12 — Substitute hardware profile for benchmarks

**Decision.** A clearly labelled substitute profile (the Arena sandbox:
2 vCPU, ~3.9 GiB RAM, no KVM — label `SB-2C4G`) is acceptable **only** for
reproducibility-only benchmark sets in 12F. It is never reported as
`HW-DEV-STD` (8+ cores, 16–32 GiB) or `HW-MOB-LOW` (physical 3–4 GiB
Android), and no performance target is declared met from substitute-profile
numbers alone.

**Rationale.** Reproducibility (same command, same raw results, honest
labels) is achievable now; target attainment is not. Labelling preserves
both facts without blocking 12F’s reproducibility work.

**Revisit when:** a genuine `HW-DEV-STD`-class runner or device is
provisioned (see PD-9).

## PD-13 — `OQ-PKG-02`: lock all optional dependencies unconditionally (12D)

**Decision (owner-approved, 2026-12-26).** `nexa.lock` v2 locks **all**
optional dependencies declared anywhere in the resolved graph, whether or
not the corresponding feature is active — the same model as Cargo. The
lockfile is therefore **invariant across feature selection**: features are a
*build-time* concern, not a *lock-time* concern, so toggling `--features`
must never change `nexa.lock` and must never trip `--locked` drift
(`E0816`). `OQ-PKG-02` is **RESOLVED** by this decision.

**Rationale.** (1) Reproducibility across the feature matrix: one lockfile
must describe the same dependency versions for every feature combination,
which is what NFR-COR-03-style byte-identity and `--locked --offline` builds
need. (2) Cargo parity: users moving between the tools get the same lockfile
semantics. (3) Active-closure locking makes the lock a function of build
flags, so two CI jobs with different features disagree about `nexa.lock` —
the failure mode is an `E0816` drift error on a tree that did not change.

**Boundaries.** This changes *which packages are recorded as resolved*, not
which packages are compiled/linked: feature activation still decides what is
built. No public registry is authorized (PD-1/`OQ-REG-01/02` unchanged), and
target-specific `cfg(...)`/`target_cfg` dependency gating is **unchanged** —
the invariance claim is about *features*, not about cross-target locking.
Locking every optional dependency can surface a previously silent resolution
error when an optional dependency is genuinely unavailable; that is intended
(Cargo behaves the same way) and must be reported with the package's solver
diagnostic (`E0834`/`E0839`) rather than silently skipped.

**Evidence of the pre-decision state (12D probe, recorded in
`reports/PHASE_12_12D_REPORT.md` §3).** Before this decision the solver
skipped every optional dependency unless the dependency edge itself declared
`features = [...]` (`compiler/nexa-pkg/src/pubgrub.rs`, root seeding and
transitive propagation), so an *activated* optional dependency was missing
from `nexa.lock` entirely: a two-run probe resolved a manifest with
`optdep = { optional = true }` and feature `extra = ["dep:optdep"]` and got
`packages = ["app"]` **both** without and with `--features extra`. The lock
was trivially invariant only because the dependency was never locked at all.

**Revisit when:** build-performance analysis shows excessive resolution work
for projects with many optional dependencies (e.g. a large optional graph
whose archives must be fetched just to lock); at that point consider
conditional/active-closure locking again with measured numbers, not
speculation.


## PD-14 — F-12D-04 severity retained (12E)

**Decision (owner-approved, 2026-12-26).** Finding **F-12D-04** (the frozen
front end has no nesting-depth limit) is **kept at Medium**. It is **not**
reclassified to High, the parser stays frozen under **PD-11**, and 12D keeps
its status `PASSED_WITH_DOCUMENTED_LIMITATIONS`. 12E-2 stays BLOCKED.

**Rationale as recorded by the owner.** (1) PD-11 (no freeze-lift in this
phase) is preserved; the parser remains frozen. (2) There is no memory
unsafety, no data corruption and no ownership/soundness impact. (3) The
documented limitation persists in `docs/release/KNOWN_LIMITATIONS.md`
(Phase 12D addendum). (4) PD-1 scopes the RC to source, and a deliberately
crafted few-hundred-deep expression is not a supported input.

**Premise correction (12E measurement — the owner's first rationale item is
wrong as written).** The owner's brief described the current behaviour as
"the parser rejects deeply nested input with a diagnostic (graceful), not
crash". That is **not** what the tree does. Re-measured in 12E on the 1.97.0
debug build with `nexa check`:

| Input | Result |
|---|---|
| 600-deep `((((1))))` | `thread 'main' has overflowed its stack` / `fatal runtime error: stack overflow, aborting`, exit **134** (SIGABRT), **0** diagnostics |
| 2,000-deep | same abort, exit **134** |
| 5,000-deep | same abort, exit **134** |

The failure is an **uncatchable process abort**, not a diagnostic. The
disposition above stands on the remaining rationale (availability-only, no
memory unsafety, frozen front end, PD-1 source scope), not on the "graceful"
premise, which is withdrawn here. `reports/PHASE_12_12E_REPORT.md` §2 records
the same correction, and the `KNOWN_LIMITATIONS.md` entry is amended to match
the measurement.

**Escalation trigger (testable).** Reclassify F-12D-04 to **High** and
re-status 12D as **BLOCKED-PD-3** if any of these becomes true:

1. an abort is reachable from input a user did not deliberately craft — e.g.
   `nexa fmt`, `nexa build` re-parsing already-accepted source, generated
   code, or ordinary editor/LSP traffic over a legitimate project;
2. the failure becomes silent acceptance or a wrong result rather than an
   abort;
3. any soundness, memory-safety or ownership impact appears;
4. the abort becomes a denial of service on a supported long-running surface
   (LSP server or agent daemon) compiling untrusted source.

None of these is established today: the measured trigger is a deliberately
crafted, few-hundred-deep expression, and the abort is loud.

**Revisit when:** PD-11 is revisited (a freeze-lift ADR would carry the depth
counter + diagnostic), or any escalation trigger above is observed.

## PD-3 Addendum (Phase 12H, 2026-12-26): PD-3 signed

**Decision (owner-approved, 2026-12-26, Phase 12H session).** PD-3 —
the security-disposition standard — is **SIGNED**. This closes
`BLOCKED-PD-3`, which had held plan §7.1 criterion 5 ("security register
complete") at *not met by construction* since 12B. The signing removes the
construction blocker; it does **not** auto-close any individual finding —
each finding is judged against the standard below by 12H's audit and is
recorded in `docs/release/SECURITY_REVIEW.md`.

**The signed standard (recorded verbatim as handed down).**

Every security finding must carry:

- ID (stable cross-report)
- Severity: Critical | High | Medium | Low | Info
- Owner component (crate / workflow / doc)
- Disposition: Fixed | Documented limitation | Accepted residual risk
  (owner sign-off) | BLOCKED | Deferred
- Residual-risk statement (required for Accepted residual risk /
  Documented limitation / Deferred)
- Next action with acceptance criteria + owner + milestone
- RC-blocking? (yes | no)
- Expiry / revisit criterion (required for Accepted residual risk and
  Documented limitation)

Rules:

- Critical/High: MUST be Fixed, OR Accepted residual risk with
  explicit owner sign-off (name + date + compensating controls +
  revisit criterion) — otherwise RC blocked.
- Medium/Low: may be Documented limitation (with expiry / revisit) or
  Deferred to a named next cycle — otherwise RC-blocking if it carries
  soundness impact or secret exposure.
- Info: recorded for traceability, no RC blocker.
- Owner sign-off (this record): the standard above is accepted. Any
  Critical/High item 12H's audit finds unmet by these rules → RC
  blocked; 12H lists them. Any Critical/High item marked "Accepted
  residual risk" must include an explicit owner approval line in the
  report (`Owner-approved PD-3-R<N>: <ID>, <compensating controls>,
  <revisit condition>`). No silent acceptance.

**Consequences.**

1. Plan §7.1 criterion 5 is now decidable on its evidence. The 12H audit
   result (`docs/release/SECURITY_REVIEW.md`, lifted from the 12D register
   plus the 12B/12C/12E items) is: **zero Critical findings; no High
   finding remains as an accepted residual risk** — `F-12D-05` (High) was
   fixed in 12D with a regression test, and the `nexa fmt` finding
   (High / RC-BLOCKER, PD-10) was fixed fail-closed in 12B. No
   `Owner-approved PD-3-R<N>` line is required by the current register,
   and none is fabricated.
2. `BLOCKED-PD-3` is closed. The interim 12B principle is superseded by
   the signed standard; where they differ, the signed standard governs.
3. **Not resolved by this addendum:** `BLOCKED-PD-9` (devices/macOS/
   Windows), `BLOCKED-PD-11` (freeze-lift; 12E-2 stays blocked),
   `F-12D-04` (Medium, kept by PD-14), `OQ-EDT-01` (OPEN, mitigated
   fail-closed), `OQ-PKG-02`'s operator-facing consequences are unchanged.
   12E-2 remains blocked; PD-11 stands.
4. The signing is a **disposition standard**, not a certification, and it
   creates no compliance claim (12D §11.4 stands).
5. Revisit: at the post-RC security review, or sooner if a Critical/High
   residual-risk acceptance is ever proposed (that proposal must carry the
   `Owner-approved PD-3-R<N>` line before it can be recorded).

**Authority:** release owner, Phase 12H session brief, 2026-12-26.
**Corresponding report notes:** `reports/PHASE_12_12H_REPORT.md` (PD-3
sign-off section) and `reports/PHASE_12_REPORT.md` (Phase 12 closure,
§12 Security findings).

---

*End of decision record. Amendments require a dated addendum here plus a
corresponding report note; silent edits to a recorded decision are not
permitted.*
