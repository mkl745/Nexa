# Nexa Phase 12-post-RC Report — Source-Only RC Formalization and Phase 13 Brief

> **Session type:** owner governance + planning session (two steps). **Not**
> a phase-closure session; **no Phase 13 implementation was performed.**
> **Overall status: PASSED** (with the limitation register in §15 — none of
> which is a failure; every limitation pre-exists and is carried verbatim).
> **Contract §15 vocabulary applies per step** (Step 1 RC-formalization:
> PASSED-with-recorded-delta; Step 2 planning: PASSED; Step 3 this report:
> PASSED).

## 1. Executive Summary

Step 1 formalized the Phase 12 evidence as a **source-only Release
Candidate** `v0.1.0-rc.1`: the declared head is `9d9814bc6bee26f9333e182
ed6e017d8cdad4e30` (Phase 12 closure head, PR #49), every non-claim is
carried verbatim, and an annotated tag `v0.1.0-rc.1` now exists (created
and pushed this session; object `46103e793310110c131af56522102b8f6996e9c9`,
dereferencing exactly to the declared head). **No release, publication,
signing or provenance action was taken or authorized; PD-1 is untouched.**
Step 2 authored `docs/architecture/PHASE_13_PLAN.md`: four priorities,
fourteen sub-milestones (13A–13N) with bounded scope, dependencies, exit
gates, an unverifiable-in-this-environment register, and a recommended
execution order (13A first). Step 3 is this report. Both local baselines
were re-verified this session (1,248/0/128; 1,318/0/164) after recovering
from one environment incident (disk exhaustion killing the first 1.100.1
rerun at link time; see §13.3).

## 2. Session Status

- **Step 1 — RC formalized:** PASSED (delta record in §3; tag §6).
- **Step 2 — Phase 13 brief authored:** PASSED (`c7a6015`).
- **Step 3 — this report:** PASSED.
- **Vocabulary note:** this is a governance+planning session; "PASSED"
  means the two owned deliverables exist and are committed/pushed with
  cited evidence; it does **not** certify the RC for any audience beyond
  a source-only consumer (PD-1) and does not start Phase 13.

## 3. Repository Baseline

- **Branch:** `arena/7debe82d-nexa` (`pr_open`, PR #49). **Starting HEAD
  this session:** drift — sandbox working tree reverted to the base
  commit `15229c3` with all Phase 12 work untracked/unstaged (same failure
  mode as 12H). Content verified byte-identical to `origin/arena/7debe82d-
  nexa` (`git hash-object` spot-checks, then aligned with
  `git reset --hard origin/arena/7debe82d-nexa`); **no local work lost;
  no force-push; no history rewrite.** Post-recovery HEAD: `9d9814b`.
- **Session commits:**
  - `fce2707` — Step 1: RC statement + CHANGELOG + README (pushed).
  - tag `v0.1.0-rc.1` — annotated, on declared head (pushed).
  - `c7a6015` — Step 2: `docs/architecture/PHASE_13_PLAN.md` (pushed).
  - `(this commit)` — Step 3: this report (pushed).
- **Declared RC head:** `9d9814bc6bee26f9333e182ed6e017d8cdad4e30` (unchanged
  by this session's commits; delta record below).
- **Environment:** Debian 12 (kernel 6.1.158+), 2 vCPU, ~3.9 GiB RAM, ~21 GiB
  root fs (filled to 100% once during the session; see §13.3), no KVM;
  profile substitute label `SB-2C4G` (PD-12).
- **Toolchains (re-provisioned this session):** Rust **1.97.0** `rustc
  1.97.0 (2d8144b78 2026-07-07)` (PyPI `arena-rust-toolchain[all]`, path
  `/tmp/arena-rust-installed/prefix/bin`); Rust **1.100.1** `rustc
  1.100.1 (20ddd0171 2026-11-25)` (PyPI `rustc-bin*`; `RUSTFLAGS` +
  `RUSTDOCFLAGS` linker recipe per `docs/tooling/SANDBOX_RUST_SETUP.md` §2;
  path `/tmp/rust100/rust/bin`). Neither ships rustup; `rust-toolchain.toml`
  pins 1.100.1 but is advisory only.
- **Date:** 2026-12-27 (this session); Phase 12 artifacts dated 2026-12-25…27.

## 4. Objectives and Acceptance Criteria

| # | Requirement (from the session brief) | Result | Evidence | Status |
|---|---|---|---|---|
| S1-1 | RC identity documented (version v0.1.0-rc.1; source-only) | Declared | `docs/release/RC_0_1_0_RC1.md` §1; CHANGELOG `v0.1.0-rc.1` section | **Met** |
| S1-2 | Declared head verified by file content | Full hash verified; CI re-confirmed green at `9d9814b` (`gh pr checks 49`, exit 0) | `git rev-parse HEAD` = `9d9814bc…`; check ledger §10 | **Met** |
| S1-3 | Honest head handling if commits added | No silent move: delta record in RC doc §2; declared head unchanged; session commits are docs/governance only | `RC_0_1_0_RC1.md` §2 | **Met** |
| S1-4 | Non-claims verbatim | 13 numbered non-claims carried (Core E0920 fences; renderers; E0846; PD-5; PD-9; Stage-7/Flutter-Kotlin; A-12G-07; deny.toml expiry 2027-12-25; W11-G1..G4; F-12D-04/PD-14; HW-* substitute; R3; no certification) | `RC_0_1_0_RC1.md` §4; CHANGELOG | **Met** |
| S1-5 | Platforms/languages summary from the two source docs | Summarized with "authoritative text" pointers; nothing promoted | `RC_0_1_0_RC1.md` §5 | **Met** |
| S1-6 | Known-limitations summary | Headline summary + `KNOWN_LIMITATIONS.md` incorporated by reference (not re-listed destructively) | `RC_0_1_0_RC1.md` §6 | **Met** |
| S1-7 | Source-build instructions | Included, execution-labelled; offline/vendored; both toolchains | `RC_0_1_0_RC1.md` §7 | **Met** |
| S1-8 | CI reproduction steps | Exact four gates + observed run ids; OQ-3 skipping; A-12G-07 noted | `RC_0_1_0_RC1.md` §8 | **Met** |
| S1-9 | Security policy pointer | `SECURITY.md` pointer + register summary (zero Critical; no PD-3-R lines) | `RC_0_1_0_RC1.md` §9 | **Met** |
| S1-10 | CHANGELOG `v0.1.0-rc.1` section with Phase 9–12 milestones + non-claim footnotes | Committed `fce2707` | `CHANGELOG.md` | **Met** |
| S1-11 | README one-sentence pointer, no marketing | One sentence added verbatim | `README.md` | **Met** |
| S1-12 | Annotated tag created/pushed; status recorded; never force | Created `v0.1.0-rc.1` → `9d9814b…`; pushed; verified via `git ls-remote --tags`; not rewritten | §6 below | **Met** |
| S2-1 | PHASE_13_PLAN.md committed; 13N–13A rigor | Committed `c7a6015`; scope/gates/dependencies/resources/acceptance criteria per Contract §15 | `docs/architecture/PHASE_13_PLAN.md` | **Met** |
| S2-2 | Recommended order recorded | §3/§4 of the plan (13K/13L/13M parallel anytime; 13A keystone; 13D before 13E; 13G before 13H) | plan §3–4 | **Met** |
| S2-3 | Unverifiable-in-this-environment register | U-1..U-11, named with handling | plan §6 | **Met** |
| S2-4 | 12H "what remains for the owner" fully classified | Every item → 13K/13L/13M/13N/13H/13B/13I/13A-fold-in, or owner action (W11-G4, R3), or explicit "not scheduled" | plan §7 | **Met** |
| S2-5 | Phase-13 acceptance criteria (§15 status ladder) | Global gates G1–G9 + per-sub-milestone exits + closure rule | plan §8 | **Met** |
| S2-6 | No implementation; no frozen edits; no PD/OQ changed | Diff is 100 % docs; frozen crates untouched; no OQ/PD disposition edited | §9, §11 | **Met** |
| S3 | This report, Part-V-compatible | §1–§21 below | this file | **Met** |

## 5. Work Completed

- Workspace-drift recovery to `origin/arena/7debe82d-nexa` (content-verified; no data lost).
- CI re-confirmed fully green at the declared head (`gh pr checks 49`, exit 0; ledger §10).
- Toolchains re-provisioned from PyPI; **both baselines re-verified** (§9).
- Step 1: RC statement, CHANGELOG, README committed and pushed (`fce2707`).
- Annotated tag `v0.1.0-rc.1` created (on declared head) and pushed.
- Step 2: `docs/architecture/PHASE_13_PLAN.md` authored and pushed (`c7a6015`).
- incident: 1.100.1 rerun #1 died at link stage on **disk exhaustion** (`ld.bfd: final link failed: No space left on device`, disk 100 %). Diagnosed, recovered (freed 18 GB by removing the already-consumed 1.97.0 target dir and download residue), reran green. Details §13.3.

## 6. Tag status (recorded, not summarized)

| Field | Value |
|---|---|
| Tag | `v0.1.0-rc.1` (annotated) |
| Points at | `9d9814bc6bee26f9333e182ed6e017d8cdad4e30` (declared RC head) |
| Tag object sha | `46103e793310110c131af56522102b8f6996e9c9` |
| Created | 2026-12-27 by this session |
| Pushed | yes — `refs/tags/v0.1.0-rc.1` visible via `git ls-remote --tags origin` |
| Forced/rewritten | no |
| GitHub Release | **none** (no release created; not authorized; `gh release` never invoked) |
| Signing/provenance | **none** (PD-1/PD-6; no `.sig`/attestation exists for any artifact) |

## 7. Architecture and Design Decisions

No architectural change was made or authorized. Decisions **referenced**
(not re-decided): PD-1…PD-14 (`docs/release/PHASE_12_DECISIONS.md`);
ADR-0018/0019 (thread-per-connection — Phase 13B will revisit via a new
ADR); ADR-0034/0035/0036/0037/0042; PD-13; the Phase 13 plan's own
pending decisions are explicitly listed there as owner gates (13A
freeze-lifts; 13B reactor + `libc` question; 13D compile-target unknown;
13G PD-5 revisit; 13H methodology sign-off; 13I trust-root ADRs).

## 8. Repository Changes

`git log 9d9814b..HEAD --stat`:

- `docs/release/RC_0_1_0_RC1.md` (new, 170 lines)
- `docs/architecture/PHASE_13_PLAN.md` (new, ~430 lines)
- `CHANGELOG.md` (+v0.1.0-rc.1 section)
- `README.md` (+1 sentence)
- `reports/PHASE_12_POST_RC_AND_13BRIEF_REPORT.md` (this file)
- **Zero product source files. Zero frozen crates. Zero tests touched.
  Zero dependencies added (none possible offline; none proposed).**

## 9. Test / Baseline Results (this session, exact)

| Toolchain | Command | Result |
|---|---|---|
| Rust 1.97.0 | `cargo test --workspace --lib --tests --offline --locked` (`CARGO_TARGET_DIR=/tmp/target-197`, since deleted post-verification) | **128 targets · 1,248 passed · 0 failed · exit 0** — exact match to `reports/PHASE_12_REPORT.md` |
| Rust 1.100.1 | `cargo test --workspace --offline --locked -j 2` with `RUSTFLAGS`/`RUSTDOCFLAGS` (`/tmp/target-1100`, retained) | **164 targets · 1,318 passed · 0 failed · CARGO_EXIT=0** — exact match |
| Non-ok/failing tests | none | `grep -E "^test result"` non-accept filter returned empty for both |
| Doc lint of docs | docs link gate re-run in 12H (277 files / 0 broken); RC/plan docs use the same relative-link discipline | pass (no re-run needed beyond 12H gate; no links of substance changed) |

Known warnings (pre-existing, not introduced): `unused_dependencies:
nexa-async` on the `nexa-net` manifest (surfaced by the 1.100.1 build;
noted; **not** fixed this session — governance only).

## 10. GitHub Actions / CI (declared head `9d9814b`, observed 2026-12-27)

`gh pr checks 49` → **exit 0**:

| Job | Result | Run/job |
|---|---|---|
| Docs, Links & Phase 1-2 Spikes | pass (17s) | `52073785245` / `161014371961` |
| Interop example (C, Python, Node) | pass (37s) | `52073785245` / `161014372062` |
| MSRV floor (1.97.0) | pass (3m3s) | `52073785245` / `161014371596` |
| OQ-1 Rust Toolchain Provisioning (1.100.1) | pass (2m45s) | `52073785245` / `161014371929` |
| Reproducibility (two clean builds, hash compare) | pass (2m21s) | `52073779290` / `161014354231` |
| SBOM + checksum manifest (CI artifact, not a release) | pass (1m41s) | `52073785206` / `161014371771` |
| Sanitizers (generated-C ASan/UBSan/LSan) | pass (1m34s) | `52073785206` / `161014371708` |
| Supply chain (cargo audit + cargo deny) | pass (3m24s) | `52073785206` / `161014371393` |
| Workflow supply-chain hygiene (SHA pins + least privilege) | pass (5s) | `52073785206` / `161014371710` |
| Build Nexa UI for Android (API 35+, NDK r28+) | pass (1m29s) | `52073785171` / `161014371354` |
| Build debug APK from 9G generators (API 35) | pass (1m35s) | `52073785171` / `161014370985` |
| API 26 / 30 / 31 / 35 emulator legs | pass (1m49s / 1m49s / 1m56s / 1m51s) | `52073785171` / `161014927663`, `...612`, `...658`, `...650` |
| OQ-3 Android NDK r30 experiment | **skipping** (manual/opt-in by design) | `52073785245` / `161014372957` |

PR #49 remains **OPEN** (not merged — merge is the owner's action). For
this session's post-RC commits (`fce2707`, `c7a6015`, and this one), CI
runs are created on push; any check still pending at report time is listed
in §15 as unobserved rather than rounded up.

## 11. Performance Results

No performance work this session. Standing record unchanged:
`docs/release/PERFORMANCE_REPORT.md` (2 of 17 provisional targets MET —
profile-independent binary sizes; 9 UNMEASURED; remainder
measured-not-declarable; `SB-2C4G` substitute profile; PD-12). No number
is cited that is not in that document.

## 12. Security Findings

Register unchanged (`docs/release/SECURITY_REVIEW.md`): zero Critical; both
Highs Fixed; F-12D-04 Medium (PD-14 triggers armed; none fired — re-probed
implicitly by the unchanged 12F evidence and no new crash was introduced;
no new code exists); F-12D-03 prospective (zero sites; CI gate); F-12D-06
(tls/db unfuzzed at scale, deferred); deny.toml ignores expire 2027-12-25.
No new findings were created; none were closed; none are claimed closed.

## 13. Issues Found and Root Causes

1. **Workspace-tree drift on session start** (repeat of the 12H failure
   mode): sandbox reset HEAD/index to the base while leaving the worktree
   intact (untracked + modified). Content verification → safe
   `reset --hard` to `origin/arena/7debe82d-nexa`. Root cause: sandbox
   snapshot handling, not git.
2. **Toolchain wipe** (same mode): `/tmp/arena-rust-installed`,
   `/tmp/target-197`, `/tmp/target-1100` all absent at session start;
   re-provisioned from PyPI per `SANDBOX_RUST_SETUP.md`.
3. **Disk exhaustion during 1.100.1 rerun** — root cause: fresh full
   workspace rebuild (`/tmp/target-1100` had been deleted in 12H) plus a
   21 GiB volume containing ~18 GB of toolchain/target residue from this
   session's double work. `ld.bfd: final link failed: No space left on
   device` on `nexa-codegen-c` test binaries. Resolution: deleted the
   already-consumed `/tmp/target-197` (8.9 GB) and `/tmp/rust-dl` +
   `/tmp/combined.tar.zst` (1.0 GB); freed to 18 GB; rerun green.
   **Lesson carried:** re-provisioning 1.100.1 for a full `--workspace`
   rebuild needs ≥ ~9 GB free; verify `df -h /` before kicking it off.
4. **Pre-existing warning:** `unused_dependencies` `nexa-async` on
   `nexa-net` (manifest) — surfaced by 1.100.1; noted, not fixed
   (governance-only session).
5. **Counting-slip carry-over in 12F §5.3** — already corrected in 12H
   (`2 MET / 9 UNMEASURED`); re-verified consistent here (no occurrences of
   the old phrasing outside the correction records).

## 14. Issues Fixed

- RC statement's own arithmetic (session draft §3/§4 finalized) — no
  product impact.
- The 12H counting slip disposition stands (corrected texts, correction
  note appended to the historical 12F report).
- Recovery of the workspace (restores the real 12H end state; no content
  changed).

## 15. Unresolved / Deferred Issues (carried, unchanged)

| Item | Severity | Why unresolved | Owner / next | Next-phase blocker? |
|---|---|---|---|---|
| A-12G-07 (Android API-35 input-job race) | Low–Medium | Fix specified 12G §7.4, intentionally not applied during release/closure sessions | **13K** | No (emulator-only claim) |
| F-12D-04 (parser deep-nesting SIGABRT) | Medium | Frozen front end (PD-11); PD-14 | **13N** (freeze-tied ADR) | No |
| F-12D-03 (16 crates w/o crate-level lint) | Low | Prospective only; 3 of 16 frozen | Folded into **13A/13B** obligations | No |
| F-12D-06 (tls/db unfuzzed) | Info | No cargo-fuzz in sandbox; review+ASan only | Post-RC hardening (owner to schedule) | No |
| deny.toml ignores | Info | Upstream has no fix release | **13L** before 2027-12-25 | No |
| W11-G1/G2/G3/G4 | Low/Info | Owner-token/runner gates | **13M** (G4 = owner action) | No |
| H-3 (no 10k-LOC corpus) / H-4 (no incremental speed-up) / H-5 (no wrk-class harness) | Perf rows unverifiable | Workload/harness absent; finding recorded | **13H** (H-3, H-5), **13B** (H-4 via ADR-0010) | No |
| R3 (second-host rebuild) | Info | One host | **owner action** | No |
| OQ-EDT-01 (whole-file fmt feature) | High (feature) | Not scheduled in Phase 13 themes | Explicitly **not scheduled** (owner decision) | No |
| OQ-PLG-01/02, OQ-REG-01/02, OQ-AGT-*, OQ-EDT-02, OQ-LSP-*, OQ-PRV-*, OQ-A11Y-*, OQ-REC-01/02, OQ-ALLOC-01, OQ-UI-* | various | All stay OPEN (no closure by implication) | see plan §7 for scheduling status | No |
| Branch protection on `main` (W11-G4) | Governance | 403/`[]` with this token | **owner action** via `gh api -X PUT repos/mkl745/Nexa/branches/main/protection` | No (source-only RC already declared) |
| CI at this session's post-RC commits (`fce2707`, `c7a6015`, this commit) | Info | Runs triggered on push; observation window not closable within the same session | Owner to re-run `gh pr checks 49`; any red at those heads should block merge until diagnosed | No (docs-only commits; product source unchanged) |

## 16. Incomplete or Experimental Features

Unchanged from `reports/PHASE_12_REPORT.md` §16 (list incorporated by
reference): preview family (SVG-only), headless Studio, interop adapters
beyond C-ABI (designed/experimental only), Android emulator-only, agent
API v1 bounded, NACR A–E bounded, LSP L1/L2 stateless, local-only package
manager, Backend-0 only, no iOS/desktop/web renderers, heap profiler
`E0847`.

## 17. Technical Debt

Unchanged priorities + plan cross-refs: A-12G-07→13K; F-12D-04→13N;
F-12D-03/06→13A/13B/post-RC; H-3/H-4/H-5→13H/13B; W11-G1..G3→13M;
deny.toml→13L; Studio write path/LSP warm index/NACR measurement/
heap profiler → not scheduled (plan §7). No debt was incurred by this
session (docs+tag only).

## 18. Compatibility Matrix (as formalized)

| Surface | Status in v0.1.0-rc.1 |
|---|---|
| Linux x86_64 / Rust 1.97.0 & 1.100.1 | verified (CI + local this session) |
| Android (emulator) API 26–35 | verified-emulator; A-12G-07 open; no device claim |
| C ABI interop (SysV x86_64) | verified |
| Python (ctypes) / Node (example) | experimental / example-grade |
| Windows / macOS / iOS / Web / WASM / JNI / Flutter / Kotlin / RN | planned/designed/unsupported — **no claim** |
| Public registry | unsupported (PD-1); PD-13 locking semantics in force |

## 19. Reproduction Instructions

```bash
# 0. Verify the declared head
git fetch origin && git checkout 9d9814bc6bee26f9333e182ed6e017d8cdad4e30

# 1. Toolchains (docs/tooling/SANDBOX_RUST_SETUP.md §1/§2)
#    1.97.0: arena-rust-toolchain[all]==1.97.0 PyPI wheels → manual tar.zst concat
#    1.100.1: rustc-bin==1.100.1 wheels; PATH=/tmp/rust100/rust/bin
#    export RUSTFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"
#    export RUSTDOCFLAGS="$RUSTFLAGS"

# 2. Baselines (expected output shown)
cargo +1.97.0 test --workspace --lib --tests --offline --locked   # 128 targets, 1248 passed, 0 failed
cargo +1.100.1 test --workspace --offline --locked                # 164 targets, 1318 passed, 0 failed

# 3. Source build of the CLI
cargo +1.97.0 build --release --locked --offline -p nexa && ./target/release/nexa doctor

# 4. Tag integrity
git rev-parse v0.1.0-rc.1^{commit}   # expect 9d9814bc…
git archive --format=tar v0.1.0-rc.1 | sha256sum   # local tree digest; not a published manifest

# 5. Gates
python3 .github/scripts/check_workflow_pinning.py && python3 tools/security/unsafe_inventory.py --check
python3 tools/release/platform_matrix.py --check
```

## 20. Handoff to Phase 13

- **Phase 13 is NOT started by this report or by any work in this session.**
  It begins only under owner-issued sub-milestone briefs.
- **First sub-milestone (recommended):** **13A — Core debts full closure**
  (freeze-lift ADRs for the four debts: P0.1 enum match double-free/leaks;
  P0.2 owned event leak; P0.3 one-shot UI closure environment; P1.1
  partial-move drop state). 13A is the keystone: it gates the honest
  expansion of the memory-safety wording and unblocks 13B/13C.
- **13A brief can be derived from** `docs/architecture/PHASE_13_PLAN.md`
  §5.13A (inputs: `CORE_DEBT_PLAN.md`, PD-2/PD-11/PD-14, ADR-0034..0037,
  12E sanitizer evidence). The derivation is the first task of the Phase-13
  kickoff session.
- **Recommended order thereafter:** 13K/13L/13M anytime (independent) →
  13A → 13B → 13C → 13D → 13F (13E stays BLOCKED-resource until a macOS
  runner exists) → 13G (PD-5 revisit) → 13H (after 13G/H-3) → 13I → 13J.
- **Files the Phase 13 agent must read first:** this file;
  `docs/architecture/PHASE_13_PLAN.md` (whole); `reports/PHASE_12_REPORT.md`
  §15/§17/§21; `docs/release/{RC_0_1_0_RC1,SECURITY_REVIEW,KNOWN_LIMITATIONS,
  PHASE_12_DECISIONS}.md`; `docs/compiler/CORE_DEBT_PLAN.md`.
- **Standing traps:** never declare a freeze lift without the ADR; never
  promote a target row without observed runs; never cite sandbox numbers
  as HW-* evidence; disk — check `df -h /` before a full `--release` build;
  `/tmp` is wiped between sessions (re-run `SANDBOX_RUST_SETUP.md`).
- **Owner actions outstanding (not Phase 13 scope):** merge of PR #49 to
  `main` (review/merge decision); branch protection on `main` (W11-G4);
  second-host rebuild for R3; deny.toml expiry enforcement owner;
  any publication decision (PD-6 path) — **none of these is authorized by
  this report**.

## 21. Final Honest Assessment

The source-only RC **exists and is properly formalized**: the declared head
is immutable, CI at it is green (this session observed; prior sessions
corroborate), both baselines reproduce exactly, the tag points at the right
commit and was created/pushed without force, and every artifact that would
make it something other than a source snapshot does not exist — by design
and by record. The Phase 13 plan is real work product: it commits the
owner-selected themes to concrete, gated, dependency-ordered sub-milestones
with an honest unverifiable register and no smuggled scope — but it is a
plan, and its binding authority begins only when the owner commissions 13
with a brief. What is **not** true after this session: that Nexa is
"production ready", that any device works, that any HW-* target is met,
that Flutter/Kotlin are beaten, that the registry is public, or that
anyone shipped a binary. None of that is claimed here or in the RC. What
is binding: PD-1…PD-14, the verbatim non-claims, and the discipline that
the next step is a brief — not a feature.
