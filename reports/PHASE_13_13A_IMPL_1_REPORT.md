# Phase 13 — 13A-impl-1 (P0.1: evidence completion + fence ratification) — Report

**Date:** 2026-12-27
**Branch:** `arena/7debe82d-nexa`
**Status:** **PASSED — ADR-0047 accepted (Proposed → Accepted for P0.1 only,
docs-only commit `1f7edbb`); implementation executed strictly within its
allowlist; evidence gate executed and green on both toolchains; zero gates
removed; zero frozen-stage files touched; B-1 remains open.**
**Decisions:** ADR-0047 (Accepted for this item only), ADR-0034 (pre-existing,
bounded P0.1).

---

## 1. Scope executed (exactly what the brief authorized; nothing else)

Per `docs/architecture/PHASE_13_13A_DESIGN.md` §5.13A order (13A-impl-1 =
P0.1 first) and ADR-0047's recorded allowlist: **evidence-only session — no
compiler change**. Delivered:

1. **ADR-0047 Proposed → Accepted** for P0.1 only (docs-only commit
   `1f7edbb`; the other three ADRs remain Proposed untouched).
2. **Extended the generated-C enum-match sanitizer matrix** in
   `compiler/nexa-codegen-c/tests/enum_match_ownership.rs` with five new
   test functions (ten O0/O2 fixture runs) exercising nested/remainder
   shapes, each run under ASan+UBSan with the leak detector enabled, with
   exact `Probe::drop` marker assertions on stdout:
   - `nested_enum_remainders_drop_exactly_once_at_o0_and_o2` — `Option<Result<Probe, I32>>`:
     binding arm, inner wildcard arm, outer wildcard arm (Err paths carry no
     payload and are covered); asserts `"DDD"`.
   - `two_level_result_option_match_drops_exactly_once_at_o0_and_o2` —
     `Result<Option<Probe>, I32>` through two match levels; each level's
     remainder drops on the wildcard arms; asserts `"DD"`.
   - `wildcard_remainder_custom_drop_field_drops_exactly_once_at_o0_and_o2` —
     a custom-`Drop` `Probe` field inside a wildcard remainder of a nested
     enum (`Option<Result<HolderD, I32>>`) and of a top-level `Option`;
     asserts `"DD"`.
   - `nested_guard_failure_preserves_scrutinee_at_o0_and_o2` — nested arm
     `Some(Some(p)) if accept`; on the failure edge the owned scrutinee is
     preserved and a later arm binds `p`; success and failure edges both
     drop exactly once; asserts `"DD"`.
   - `borrowed_derived_view_uses_and_scrutinee_reusable_at_o0_and_o2` — a
     borrowed match whose payload-derived views are used in-arm (including a
     reborrow); the borrowed scrutinee is reused by a later match; asserts
     success and empty stdout.
3. **`KNOWN_LIMITATIONS.md`** P0.1 entry: added the Phase 13A evidence bullet
   (extension + retained boundaries restated; no other section touched).
4. **`MEMORY_MODEL.md`** §1.1: added an additive note (contract widened in
   differential-test coverage only; normative content unchanged).

No other path was edited. In particular: no `compiler/` source besides the
one test file; no `runtime/`; no frozen file; no ADR other than ADR-0047's
Status transition; no gate removed, relaxed or reworded.

## 2. Baselines (verified fresh this session at the working tree content)

Checkout recovery: the sandbox had reverted HEAD/index to base `15229c3`
(known failure mode); spot-checks confirmed all deliverable files byte-equal
to origin's blob hashes; `git reset --hard origin/arena/7debe82d-nexa`
(local-only; no force-push, no history rewrite) restored `992d539`; tree
clean before work.

| Toolchain | Result this session (at HEAD before commits, and at impl head) |
|---|---|
| Rust 1.97.0 (`arena-rust-toolchain` prefix) — `cargo test --workspace --locked --offline --lib --tests` | **GREEN — 1,248/0/128 at `992d539`** (13A-design pre-condition re-verified this session; `CARGO_EXIT=0`) → **GREEN — 1,253/0/128 at the impl head** (`/tmp/final_197_impl1.log`) |
| Rust 1.100.1 (`rustc-bin` prefix; `RUSTFLAGS`/`RUSTDOCFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"`, `-j 2`) — `cargo test --workspace --locked --offline` (doctests included) | **GREEN — 1,318/0/164 at `992d539`** → **GREEN — 1,323/0/164 at the impl head** (`CARGO_EXIT=0`; 0 `failed [1-9]` lines; `/tmp/final_1100_impl1.log`) |

**Per-suite delta (both toolchains): exactly +5, all in the
`enum_match_ownership` test binary; every other suite unchanged (128 and
164 suites respectively).** `enum_match_ownership`: 3 → 8 tests, all green
at O0 and O2 (each extended fixture compiled, linked with the host ASan
runtimes, executed with `ASAN_OPTIONS=detect_leaks=1:halt_on_error=1` and
`UBSAN_OPTIONS=halt_on_error=1:print_stacktrace=1`).

Doctest note (1.100.1): `--workspace` includes doctests; the 1.97.0 path
remains `--lib --tests` per the standing recipe; the two scopes are reported
separately and both match the declared Phase-12 baselines.

## 3. ADR-0047 acceptance (docs-only commit `1f7edbb`)

`docs/decisions/ADR-0047-p0-1-enum-match-evidence-completion.md`:
`Status: Proposed` → `Accepted for 13A-impl-1 / P0.1 only (2026-12-27)` +
`Status transition` note. ADR-0048/0049/0050 remain Proposed. The accepted
ADR's recorded allowlist:

| Path | Authorized change |
|---|---|
| `compiler/nexa-codegen-c/tests/enum_match_ownership.rs` | Extend matrix (§Decision-1); existing tests unchanged |
| `docs/release/KNOWN_LIMITATIONS.md` | P0.1 entry only |
| `docs/specification/MEMORY_MODEL.md` | §1.1 only, additive |
| `reports/PHASE_13_13A1_P0_1_REPORT.md` | ADR-named report path |

**Report-path variance (recorded, not silent):** the accepted ADR's allowlist
line names `reports/PHASE_13_13A1_P0_1_REPORT.md`; the 13A-impl-1 session
brief (the owner's authorization channel for this session) mandates
`reports/PHASE_13_13A_IMPL_1_REPORT.md`. This report is that mandated file —
the only session report created; the ADR file itself is not edited to match
(post-acceptance text is frozen); no additional report path is created. The
variance is documentation-naming only; content and any other path are
exactly as authorized.

## 4. Fail-before / pass-after — honest statement

ADR-0047 is an **evidence-only** artifact: this session authorized **zero**
compiler changes, and the bounded P0.1 fix predates Phase 13 (Phase 10.5b,
ADR-0034; re-verified 12E and in the design session). A pre-fix fail-before
on this tree therefore **cannot exist by construction**; ADR-0047's
verification gate (2) as drafted presumed a pre-existing failing state and
its literal wording ("fails … against pre-13A behavior") is not satisfiable
for a test-only session. What was executed instead, honestly:

- The canonical fail-before evidence remains the historical record (the
  9B.1d-era reproducer and its ASan/leak findings:
  `reports/PHASE_09_9B1D_CLEANUP_REPORT.md`,
  `reports/PHASE_09_9B1D_OPTION_RESULT_PROBE.md`, and the 9B.2-era HANDLER
  repro `reports/PHASE_09_9B2_IMPL_B_REPORT.md` §12 for the P0.2-shaped
  analog). 12E recorded those failures as now-passing evidence.
- **Any substantive failure of a new case at O0/O2 was STOP-and-amend per
  ADR-0047 §Decision-3** (report `reproduced-open`, no fix authorized). No
  new case failed for a soundness reason — the two failures observed along
  the way were fixture-authoring defects caught by the harness itself, not
  compiler defects (see §5).
- The substantive gate — exact-drop assertion + sanitizer-clean execution at
  O0 **and** O2 with LSan — is green for all five added fixtures and for
  the pre-existing matrix (`DDDDDD` unchanged, 8/8 in the binary on both
  toolchains).

If the owner wants the ADR-0047 gate wording corrected, that is a one-line
docs amendment requiring explicit authorization — not performed here.

## 5. Failures encountered and resolution (nothing weakened, nothing hidden)

1. Initial fixtures used `use std::console::write` **without** the trailing
   `;`; sema fixture parse failed (`E0002`). Fixed by matching the committed
   fixture convention (`use std::console::write;`) — four sites.
2. Mixed nested-enum arms such as `Some(Ok(p))` + `Some(Err(_))` are rejected
   by the enum exhaustiveness analysis (`E0220`, "missing variant(s)
   `Some`"): nested payload variants do not union-cover their outer
   constructor in this checker; an arm at the same nesting level must stay
   or end in a wildcard (as in the committed `nested_option` fixture).
   Arms were rewritten to the equivalent `Some(Some(p)) | Some(Ok(p)) …
   remaining-alternative arms + Some(_)` form; the binding-arm-then-wildcard
   structure keeps every intended execution path (a binding arm over an
   `Err` payload was never constructible).
3. `nested_enum_remainders_drop_exactly_once_at_o0_and_o2` initially asserted
   `"DDDD"` (miscount on my part: the fixture constructs exactly three
   `Probe` values). The exact-drop assertion fired (`left: "DDD"`) and was
   corrected to `"DDD"` after recounting every construction and arm — i.e.
   the assertion worked as intended and forced the audit; no assertion was
   deleted or weakened, and no sanitizer finding was present in either run.
4. `W0201` (`unused Result` on `write(…)` in `Drop` impls) appears as a
   warning in the existing fixture convention and is preserved verbatim.

No existing test was modified, weakened, deleted or quarantined. Test counts
changed only by addition (+5 per toolchain).

## 6. Gates: removed / narrowed / retained

**Removed: none. Narrowed: none.** ADR-0047 authorizes no gate change.
Retained and re-executed green at the impl head (1.97.0; the 1.100.1 run
likewise reported `0 failed` across all 164 suites):

| Fence | Suite | Result |
|---|---|---|
| `E0920` State-enum recursive gate | `state_enum_gate` | 23 passed (12E count matches) |
| `E0920` interior-mutability gate | `state_interior_gate` | 8 passed |
| Broad State gates also green | `state_update_noncopy`, `state_noncopy_runtime` (via workspace), `get_clone` wiring tests | green (0 failed) |
| `E0920` one-shot capture partial move | `state_one_shot_cleanup` | 4 passed |
| `E0920` capture narrowing deferred to 13A-impl-3 | `state_one_shot_cleanup::partial_moves_inside_nested_captures_remain_fenced` | present, green |
| P1.1 bounded contract | `partial_move_cleanup` | 1 passed |
| P1.2 bounded contract | `owned_reassignment` | 1 passed |
| Ordinary `.clone()` + `E0801` | `ordinary_clone` | 7 passed |
| Match remainder + declaration workaround retention | `enum_payload_workaround` | 4 passed |
| P0.2 dispatch fixture + Handler matrix | `native_tests` | 37 passed |
| `E0201` borrow fences ×2 | `enum_match_ownership` (pre-existing) | green, unchanged |

The fence list itself (`CORE_DEBT_PLAN.md` §2/§5, `KNOWN_LIMITATIONS.md`)
is unchanged by this session, per the ADR's explicit "keep retained fences"
ratification role.

## 7. Freeze-lift ledger / PD status

- **PD-11: fully preserved.** No `compiler/nexa-parser`, `nexa-sema`,
  `nexa-hir` file was touched (`git diff --stat` shows none); no lift was
  needed or consumed. Frozen crates' diffs are empty.
- **PD-14 / F-12D-04: untouched.** Parser unchanged; F-12D-04 remains Medium,
  Deferred; PD-14 triggers (1–4) remain armed and un-fired; §11 of the
  design doc applies unchanged. No PD-14 evaluation occurred (nothing
  parser-related was required).
- **PD-2 / B-1:** unchanged. This session produces evidence for the P0.1
  *bounded* contract only; no memory-safety wording upgrade is claimed for
  any item, and B-1 stays open until all four debts close under their own
  impl sessions plus a separate owner-commissioned closure review.
- **PD-9, PD-4, PD-5, PD-6:** unchanged. **A-12G-07:** stays OPEN.
  **deny.toml** untouched (2027-12-25 expiry still forces 13L).

## 8. OPEN OQs preserved

None resolved, narrowed, reworded or scheduled by this session — including
(non-exhaustively) `OQ-RND-05`, `OQ-ANI-03`, `X-29` (stays OPEN;
`E0603` unchanged), `OQ-EDT-01/02`, `OQ-PLG-*`, `OQ-A11Y-*`, `OQ-REC-*`,
`OQ-REG-*`, `OQ-PKG-01`, every `OQ-UI-*`, `A-12G-07`, `E0846`, `E0847`.

## 9. Registers and dependencies

- `KNOWN_LIMITATIONS.md`: P0.1 entry only (evidence bullet added; fences
  restated; no other section touched).
- `MEMORY_MODEL.md`: §1.1 additive sentence only.
- `SECURITY_REVIEW.md`, `UNSAFE_INVENTORY.md`, `COMPATIBILITY_MATRIX.md`,
  `CORE_DEBT_PLAN.md`: unchanged (no new finding; no `unsafe`; no gate
  change). 13A-impl-1 performs no register reordering.
- **Later milestones:** 13A-impl-2 may start only on explicit owner
  commission; nothing here authorizes or begins it, nor 13A-impl-3/4, nor
  13B/13C. ADR-0048 (`P1.1`, static projected reinitialization) remains
  Proposed and untouched; per the design's order and 3→2 dependency note,
  **handoff to 13A-impl-2 (P1.1, ADR-0048)** is the next step — strictly
  after owner approval of that session.
- Boundary (unchanged from design): 13A may unblock UI *prerequisites* only;
  every 13C item remains gated as recorded (pending futures need 13B's
  reactor; TextField needs `OQ-RND-05`; transitions need `OQ-ANI-03`; async
  handlers need `X-29`/`E0603`/ADR-0022 staging). No 13B/13C claim is made
  or implied. `v0.1.0-rc.1` and declared head `9d9814b` untouched.

## 10. Lint/format status of touched crates (`nexa-codegen-c`)

- `rustfmt` (default rules, edition 2021) on `tests/enum_match_ownership.rs`:
  my additions are clean; the single remaining diff is the pre-existing
  `use nexa_mir::{OptLevel, VerifiedMir, compile_hir_to_verified_mir};` line
  (line 21), unchanged from base and present when CI was green — left
  byte-identical to avoid unrelated reformatting of history.
- `cargo clippy -p nexa-codegen-c --all-targets --locked --offline -- -D warnings`
  (Rust 1.97.0, `/tmp/target-clippy`): **exit 0**, no warnings.
- Frozen crates: not in scope; untouched.

## 11. Commits and CI record

| Commit | Content |
|---|---|
| `1f7edbb` | 13A-impl-1: accept ADR-0047 (P0.1) — docs-only, 1 file |
| `8bee158` | 13A-impl-1: extended P0.1 evidence matrix + docs + this report (code/tests/docs + report in one commit, per the per-step gate) |

Push: `origin/arena/7debe82d-nexa` (no force-push; no history rewrite; no
tag; RC untouched). CI at `8bee158`: **green, observed after push** —
`gh pr checks 49` exit 0; `Nexa CI` run `52157791915` (`completed/success`),
`Nexa Release Gates` run `52157791909` (`completed/success`), `Android 9G
Integration` run `52157791936` (`completed/success`); `Sanitizers`,
`Reproducibility`, `Supply chain`, `MSRV floor (1.97.0)`, `Docs, Links`
all pass; `OQ-3 Android NDK r30 Experiment 9A` skipping (by design).
PR #49 stays OPEN (merge is an owner action); W11-G4 (branch protection)
remains an owner action, unverifiable here. This CI-record update is a
docs-only follow-up commit; no deliverable content changed (§§1–13 unchanged
in substance).

## 12. Handoff to 13A-impl-2 (P1.1 — ADR-0048), and stop

- **Inputs ready:** design doc §5.13A; ADR-0048 (Proposed); this report;
  baselines green at impl head (1,253/0/128; 1,323/0/164); P0.1 no longer
  blocks ordering (this session complete).
- **Binding on 13A-impl-2 (from the design, not re-litigated here):**
  accept ADR-0048 only in its own session; strictly the recorded allowlist
  (`verify.rs`, `lower.rs`, `emit.rs` + tests + docs); fail-before/pass-after
  at O0/O2 ASan+UBSan+LSan; narrow the write-overlap `E0913` only after the
  matrix passes; retained rejections for dynamic/`Deref`/`VariantField`/
  user-`Drop` writes; both baselines re-verified or explained per-suite
  delta; no 13A-impl-3/4 start without their own commissions; no freeze used
  here either (`verify.rs`/`lower.rs`/`emit.rs` are not frozen); PD-14
  untouched.
- **This session stops here.** No 13A-impl-2 work has been started; no
  other sub-milestone has been started.

## 13. Non-claims (preserved)

No P0.1 closure is claimed beyond the evidence enumerated in §1 and §2; no
memory-safety wording upgrade (PD-2) is authorized; nothing is "memory-safe"
unqualified; no language-semantics, performance, platform, certification,
production-readiness or comparative claim is made; no State-operation gate
moved; `Option<Debug>`-style Debug output differences across toolchains are
not implicated (no probe counter changed); the sanitizer evidence covers the
named fixture paths only, not the whole language.
