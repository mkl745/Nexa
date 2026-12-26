# Phase 12E Report — Compiler/Runtime Correctness and Core-Debt Verification

> **Document status:** Phase 12E execution record (2026-12-26), built
> incrementally — one section per step commit (Hard Gate rule 5).
> **Plan:** `docs/release/PHASE_12_PLAN.md` §5.4 (12E scope), §7.3 (gate
> classes), §10 (gate), §11 (handoff) — normative.
> **Decisions:** `docs/release/PHASE_12_DECISIONS.md` (PD-1 scope, PD-2 claim
> scope, **PD-14 F-12D-04 severity**, PD-3/PD-9/PD-11 still blocked).
> **Phase 12 overall status:** `INCOMPLETE` (12F, 12G, 12H not started).
> **12E primary status:** assigned in §1.

## 1. Status

**Phase 12E primary status: `PASSED_WITH_DOCUMENTED_LIMITATIONS`.**
**12E-1 (evidence): complete. 12E-2 (fixes): `BLOCKED-PD-11` — not attempted,
by instruction and by plan.**
**Phase 12 overall: `INCOMPLETE`** — 12F, 12G, 12H have not started; **no
release candidate is declared**; nothing here is a certification.

Why not simply "PASSED": 12E is an *audit*. Every Core-debt item is classified
with executed evidence (§4), every fence still produces its documented
diagnostic (§4.8), the sanitizer suites run (§5), compiler correctness and
runtime reliability are exercised (§6, §7) — and two things remain open by
design:

1. **12E-2 is blocked.** The fixes 12E would deliver (P0.1 general enum match,
   P1.1 general partial moves, any sema/HIR/MIR change) require a freeze-lift
   that PD-11 forbids. The plan says so explicitly
   ("12E-2 … BLOCKED until an explicit freeze-lift or ADR authorization per
   ADR-0034 and `CORE_DEBT_PLAN.md` step 0"). It was not attempted.
2. **B-1 is not closed.** No item in this report closes Core-debt B-1 beyond
   what Phases 10.5c–h already delivered: the *bounded* contracts stand, the
   fenced remainder stands, and no universal ownership soundness is claimed.

**What 12E adds that did not exist before:** a mechanical NFR-MNT-03
diagnostic-contract gate (§6.4), a mechanical LeakSanitizer-suppression
inventory (§5.3), a configurable bounded leak soak with a recorded 100,000-
request run (§7.3), and the first end-to-end re-verification of the seven
Core-debt classifications against executed tests rather than design text.

**Escalation, stated plainly:** 12E changes nothing about 12D's escalation.
F-12D-04 is still the finding that decides whether 12D is `PASSED_WITH_
DOCUMENTED_LIMITATIONS` or `BLOCKED-PD-3`; the owner reviewed it and retained
Medium (§2.1), with the factual premise corrected.

## 2. Owner decisions recorded in 12E

### 2.1 PD-14 — F-12D-04 stays Medium; the "graceful" premise is withdrawn

Recorded in `docs/release/PHASE_12_DECISIONS.md` **PD-14** (owner-approved,
2026-12-26) and in the `docs/release/KNOWN_LIMITATIONS.md` Phase 12D addendum.

**Decision as directed:** F-12D-04 is **kept at Medium**, not reclassified to
High; PD-11 is preserved (parser stays frozen); 12D stays
`PASSED_WITH_DOCUMENTED_LIMITATIONS`; 12E-2 stays `BLOCKED-PD-11`.

**One rationale item could not be recorded as stated.** The owner's brief
justified Medium partly on "the parser rejects deeply nested input with a
diagnostic (graceful), not crash or silent acceptance". The tree does not do
that. Re-measured in 12E on the 1.97.0 debug build (`nexa check`, this
sandbox):

| Input | Observed | Exit |
|---|---|---|
| 600-deep nested `(` | `thread 'main' has overflowed its stack` / `fatal runtime error: stack overflow, aborting`, 0 diagnostics | **134** (SIGABRT) |
| 2,000-deep | same abort, 0 diagnostics | **134** |
| 5,000-deep | same abort, 0 diagnostics | **134** |

The failure is an **uncatchable abort**, not a diagnostic, so the "graceful"
sentence is withdrawn in both the decision record and the limitations entry,
and the disposition stands on the remaining grounds (availability-only, no
memory unsafety, no data corruption, frozen front end, PD-1 source-only
scope). This is a correction of a premise, **not** a re-litigation of the
owner's severity call: Medium was decided and is recorded as decided.

**Escalation trigger (now testable, in PD-14 and `KNOWN_LIMITATIONS.md`):**
reclassify to High and re-status 12D as `BLOCKED-PD-3` if (1) the abort becomes
reachable from input a user did not deliberately craft (formatter, build, or
LSP re-parsing accepted source), (2) it becomes silent acceptance or a wrong
result, (3) any soundness/memory-safety impact appears, or (4) it becomes a
denial of service on a supported long-running surface compiling untrusted
source.

### 2.2 Decisions that stay blocked — untouched by 12E

| Decision | Status | 12E action |
|---|---|---|
| PD-3 security-disposition standard (owner sign-off) | **BLOCKED-PD-3** | none — not attempted |
| PD-9 physical devices / macOS / Windows runners | **BLOCKED-PD-9** | none — no device claim made |
| PD-11 frozen-stage freeze-lift | not authorized | none — 12E-2 not attempted |
| PD-2 memory-safety claim scope | owner-approved | reused: bounded contracts only |

**12G hand-off respected:** the Android 9G API-35 emulator input flake
(`adb`-input timing, recorded in the 12D report §10.4) is a 12G
flake-stability item. **12E did not touch it** — the plan does not assign it
to 12E.

## 3. Scope actually executed (plan §5.4 read on disk)

Plan §5.4 defines 12E as two legs:

| Leg | Plan text | 12E action |
|---|---|---|
| **12E-1** | "evidence only; no frozen-stage edits" — four items: (1) Core-debt matrix from `CORE_DEBT_PLAN.md` §5, (2) sanitizer-instrumented C-backend tests + LSan-disable listing, (3) compiler correctness (W3), (4) runtime reliability (W4) | **executed in full** — §4, §5, §6, §7 |
| **12E-2** | "fixes; BLOCKED until an explicit freeze-lift or ADR authorization per ADR-0034 and `CORE_DEBT_PLAN.md` step 0" — P0.1 enum match, P1.1 partial moves, any sema/HIR/MIR change | **not attempted** — `BLOCKED-PD-11` (§8) |

The session brief asked for 12E-1 ("unblocked portion: runtime/backend
reliability + UI/mobile quality audit") and instructed that 12E-2 stay blocked
if the plan keeps it PD-11-gated. It does; see §8 for the exact wording.

**Constraints honoured:** frozen `nexa-parser` / `nexa-sema` / `nexa-hir`
sources untouched (`git diff --stat` empty for those three paths); no new
external crates.io dependency (the new tests use only in-tree crates); no test
weakened or deleted (one test gained an env-configurable, default-identical
iteration count — §7.3); source preservation (Contract §13) and fail-closed
defaults unchanged; no OQ resolved; no RC declared.

## 4. 12E-1 item 1 — Core-debt evidence matrix (`CORE_DEBT_PLAN.md` §5)

Every item is classified **fenced** (a diagnostic blocks the shape),
**closed-with-evidence** (a bounded contract is implemented *and* a sanitizer +
exact-drop regression runs green), or **reproduced-open** (still broken). The
plan forbids inferring closure from design text, so each row names the test that
produced the evidence and the result of running it in 12E.

**Bottom line: no item is `reproduced-open` today, none is closed
unboundedly, and nothing in this matrix can be closed further without 12E-2
(PD-11).** The "closed" column always means *within the stated shape set*; the
fenced remainder is what keeps B-1 open.

| Item | Classification | Evidence executed in 12E | Fence that still fires |
|---|---|---|---|
| **P0.1** enum match ownership (builtin `Option`/`Result`) | **closed-with-evidence (bounded) + fenced elsewhere** | `nexa-codegen-c/tests/enum_match_ownership.rs::option_result_match_matrix_is_sanitizer_clean_with_exact_drops` — O0/O2, ASan+UBSan, `detect_leaks=1`, stdout `DDDDDD` (six `Probe` payloads dropped exactly once) | `E0201` on materializing a borrowed payload as owned and on returning it (`borrowed_enum_payload_cannot_be_materialized_as_owned_string`, `…cannot_escape_as_owned_return_value`); `E0920` on non-Copy enum State ops (row P2/10.5h) |
| **P0.2** owned event temporary on generated Handler dispatch | **closed-with-evidence (bounded)** | `nexa-codegen-c/tests/native_tests.rs::generated_owned_event_parameters_drop_exactly_once_at_o0_and_o2` — ignored / observed / forwarded event, O0/O2, ASan+UBSan, `detect_leaks=1`, stdout `EEE` | stale/rejected dispatch keeps its runtime drop glue; ordinary closure-parameter ownership stays gated (not exercised) |
| **P0.3** one-shot UI closure environments | **closed-with-evidence (bounded)** | `nexa-codegen-c/tests/state_one_shot_cleanup.rs::one_shot_state_closures_drop_fresh_skipped_moved_and_remaining_captures` — fresh *and* skipped initializer, moved capture, remaining captures; LSan on; plus `persistent_handler_environment_remains_owned_until_handle_release` and `persistent_hook_environment_remains_owned_until_runtime_clear` proving the opposite (runtime-owned) case | `E0920` on partial moves out of a closure-environment capture (`partial_moves_inside_nested_captures_remain_fenced`) |
| **P1.1** partial moves / remainder cleanup | **closed-with-evidence (bounded) + fail-closed remainder** | `nexa-codegen-c/tests/partial_move_cleanup.rs::partial_move_remainder_cleanup_is_exact_and_sanitizer_clean_at_o0_and_o2` (ASan+UBSan+LSan); `nexa-mir` `verify::ownership_path_tests` — 22 tests (4 accept / 18 reject), including `rejects_partial_move_through_dynamic_index`, `…through_user_drop_container`, `rejects_use_of_a_previously_moved_static_field`, `branch_join_allows_remainder_drop_but_not_a_maybe_moved_read` | dynamic index / deref / borrowed-place / user-`Drop`-container partial moves rejected; `E0913` verifier negatives; `E0920` State backstop |
| **P1.2 / 10.5f** owned reassignment | **closed-with-evidence (bounded)** | `nexa-codegen-c/tests/owned_reassignment.rs::owned_reassignment_cleanup_is_exact_and_sanitizer_clean_at_o0_and_o2` (RHS-once order, old + replacement drops, ASan+UBSan+LSan); verifier `rejects_projected_reassignment_without_preceding_drop`, `rejects_drop_bearing_dynamic_index_reassignment` | unsupported projections fail closed; moved/uninitialized targets are not reinitialized |
| **P2 / 10.5g** ordinary `.clone()` | **closed-with-evidence (bounded)** | `nexa-codegen-c/tests/ordinary_clone.rs::ordinary_clone_supported_shapes_are_independent_and_drop_exactly_once_at_o0_and_o2` (ASan+UBSan+LSan) | `E0801` on unsupported root/child shapes (`unsupported_root_and_child_clone_shapes_remain_e0801_gated`); custom `impl Clone` untouched |
| **P2 / 10.5h** non-Copy `State::update` | **closed-with-evidence (bounded)** | `nexa-codegen-c/tests/state_update_noncopy.rs::noncopy_state_update_reassignment_drops_exactly_once_at_o0_and_o2` (ASan+UBSan+LSan) | `E0920` recursive-enum + interior-mutability gates unchanged (`state_enum_gate`, `state_interior_gate`); Copy-only `get` unchanged |

### 4.1 Why "closed-with-evidence" is not "B-1 closed"

The plan's gate is "every Core item classified with evidence; no fence removed
without evidence; any unfixed item remains RC-BLOCKER for safe-subset
memory-safety claims unless PD-2 removes that claim." Under PD-2 the RC claims
the *bounded* checked safe subset and lists the fenced remainder as an explicit
non-claim, so B-1 stays open in the register while no unbounded claim is made.
12E neither narrows nor widens that; 12E-2 is what would.

### 4.2 What was *not* re-derived in 12E (stated, not smoothed over)

* The Phase 09 ASan/LSan **reproductions** of P0.1/P0.2/P0.3/P1.1 are not
  re-run as "failing" cases: they now pass, which is the point. I did not
  bisect which commit fixed each one; the reports cited in
  `CORE_DEBT_PLAN.md` §2 and the `KNOWN_LIMITATIONS.md` entries carry that
  history.
* **User-enum** non-Copy match ownership remains genuinely unfixed — it is
  *fenced* (`E0920` State gate), not fixed, and the P0.1 matrix above covers
  the builtin `Option`/`Result` instantiations only.
* The MIR verifier is a *lowering* checker. Its 22 ownership-path tests
  constrain what codegen may accept; they are not a formal soundness proof and
  no such proof is claimed (Contract §11 wording unchanged).

### 4.3 Fences re-verified: each documented diagnostic still fires

| Code | Meaning | Tests executed (green) |
|---|---|---|
| `E0920` | State enum / interior-mutability / unsupported-ownership gate | `state_enum_gate` 23, `state_interior_gate` 8, `get_clone_wiring` (`option_string_get_clone_remains_e0920`, `mutex_get_clone_remains_e0920_without_duplicate_diagnostics`, `user_enum_get_clone_remains_e0920`, `string_get_remains_copy_only`), `state_one_shot_cleanup` (nested-capture partial move) |
| `E0801` | Unsupported profile/backend shape | `ordinary_clone` (`unsupported_root_and_child_clone_shapes_remain_e0801_gated`), `native_tests::handler_typed_component_in_core_profile_rejected_with_e0801` |
| `E0913` | MIR verifier: use-after-move / double drop | `nexa-mir::rejects_use_after_move_and_double_drop_e0913` |
| `E0201` | Borrow/ownership violation (borrowed payload materialized as owned) | `enum_match_ownership` (2 negatives) |
| `E0412` | Forwarded/non-Copy `borrow` prop across a component boundary | `sync_reactive_e2e::composed_forwarded_borrow_str_prop_is_rejected_e0412`, `composed_non_copy_struct_borrow_is_rejected_e0412` |

No fence was removed, relaxed or reworded in 12E. **12E-2 remains the only path
to generalising them, and it is blocked (§8).**

## 5. 12E-1 item 2 — Sanitizer-instrumented C-backend evidence

### 5.1 What ran

`cargo test -p nexa-codegen-c --lib --tests` on 1.97.0 (this sandbox, 2026-12-26):
**19 targets (lib + 18 test files), 186 tests, 0 failed**, 84 s wall clock. (The package's doctest step
cannot run on 1.97.0 — that toolchain ships no `rustdoc`; the 1.100.1 run
covers doctests, §10.1.) The sanitizer-relevant subset:

| Fixture family | Tests | Sanitizers | Leak check |
|---|---|---|---|
| `enum_match_ownership.rs` | 3 | ASan + UBSan | enabled |
| `enum_payload_workaround.rs` | 4 | ASan + UBSan | enabled |
| `native_tests.rs` | 37 | ASan + UBSan | enabled (2 sites) |
| `state_one_shot_cleanup.rs` | 4 | ASan + UBSan | enabled |
| `partial_move_cleanup.rs` | 1 | ASan + UBSan | enabled |
| `owned_reassignment.rs` | 1 | ASan + UBSan | enabled |
| `ordinary_clone.rs` | 7 | ASan + UBSan | enabled |
| `state_update_noncopy.rs` | 1 | ASan + UBSan | enabled |
| `state_noncopy_runtime.rs` | 11 | ASan + UBSan | **suppressed** (2 sites) |
| `get_clone_wiring.rs` | 18 | ASan + UBSan | **suppressed** (1 site) |
| `async_e2e`, `clone_fn_generation`, `drop_fn_generation`, `schedule_execution`, `sync_reactive_e2e`, `ui_run_e2e` | 63 | ASan + UBSan | enabled |
| `runtime/nexa-ui/tests/*_abi_smoke.rs` (5 files) | 6 | ASan + UBSan | enabled |

Totals from the generated inventory: **21 sanitizer-running test files, 159
`#[test]` functions, 23 `ASAN_OPTIONS` call sites — 20 leak-checking, 3
suppressed in 2 files.**

### 5.2 Toolchain reality (unchanged from 12A)

`gcc` 12.2 is present; **clang is absent**, so this is gcc's ASan/UBSan/LSan, not
the clang/LLVM matrix the plan would prefer, and it is a *local* run rather than
a CI job. That limitation is unchanged and is restated in §12.3.

### 5.3 LeakSanitizer suppressions, listed exactly (and now gated)

The plan's wording — "record which tests disable LeakSanitizer … listed
exactly, not generalized" — cannot be met by prose that nobody re-checks. 12E
adds a mechanical inventory and gate:

* `tools/verify/sanitizer_evidence.py` scans the test tree, classifies every
  `ASAN_OPTIONS` call site, and fails (`--check`) when a suppression is not in
  `tools/verify/lsan_baseline.json`, when a baseline reason is empty, or when a
  baseline entry has gone stale.
* `tools/verify/test_sanitizer_evidence.py` — 9 self-tests, **9/9 green**.
* Generated, reviewable evidence: **`docs/release/SANITIZER_EVIDENCE.md`**.
* CI: the Docs job now runs the self-test plus `--check` next to the 12D
  unsafe-inventory gate.

The exact current suppression list (2 files, 3 call sites):

| File | Sites | Why (verbatim from the baseline) |
|---|---|---|
| `compiler/nexa-codegen-c/tests/get_clone_wiring.rs` | 1 | `State::get_clone` component fixtures run against process-lifetime UI state arenas, so LSan would report the arena rather than an ownership defect. ASan/UBSan stay enabled, and the direct C harness asserts independent clone lifetimes and exact drops explicitly. |
| `compiler/nexa-codegen-c/tests/state_noncopy_runtime.rs` | 2 | `UiStateSlot` storage is process-lifetime byte storage without slot teardown (`KNOWN_LIMITATIONS` "Arena lifetime and teardown"), so LSan reports retained slots rather than a missed drop. ASan/UBSan stay enabled and the same fixtures assert exact drop counters, which is what catches a missed or doubled drop here. |

**This is not a leak-free claim for those two files.** It is the documented
arena limitation applied to two harnesses, with ASan/UBSan still on and
exact-drop counters still asserted. The gate makes any *new* suppression a
review event instead of a silent edit.

## 6. 12E-1 item 3 — Compiler correctness (W3) evidence

Six dimensions, each with the suite that carries it and the result of running it
in 12E. Everything below ran on 1.97.0 in this sandbox on 2026-12-26; counts are
per crate because that is how the evidence was collected.

| Dimension | Suite(s) executed | Result |
|---|---|---|
| Parser / type / ownership **negative** diagnostics | `nexa-parser` 3 targets (**66** tests), `nexa-sema` 2 targets (**85** tests), incl. `regression_errors_fixture_is_clean` and the `codes_of`-based negative assertions | all green, 0 failed |
| IR / MIR verifier | `nexa-hir` 2 targets (**13** tests), `nexa-mir` 2 targets (**32** tests) — `rejects_invalid_cfg_edge_e0910`, `rejects_type_mismatch_e0911`, `rejects_uninitialized_read_and_return_e0912`, `rejects_use_after_move_and_double_drop_e0913`, `rejects_invalid_reference_and_oob_ids_e0914`, `rejects_unsupported_lowering_state_e0915`, plus the 22 ownership-path tests | all green, 0 failed |
| Codegen determinism | `nexa` `determinism_tests`: `emitted_surfaces_are_byte_identical_across_runs_and_directories`, `nidl_generation_is_byte_identical_across_runs_and_directories` (**2** tests, `--no-cache` on both runs so a cached copy cannot fake the result) | green |
| Debug information (`nexa debug` D1) | `nexa` `debug_profile_cli` (**8** tests): `debug_status_json_and_human_report_honest_stage_d1`, `debug_dap_and_unsupported_modes_fail_honestly_with_e0847`, `doctor_succeeds_and_shows_optional_debugger_and_perf` | green |
| Incremental cache invalidation (`nexa build` cache) | **new** `nexa` `build_cache_cli` (**1** test, 6 properties) + `nexa-build` CAS units (**44** tests incl. `cache_key_is_sensitive_to_every_field`) | green |
| Diagnostics format (NFR-MNT-03) | **new** `nexa` `diagnostic_contract` (**2** tests, **19** diagnostics over **8** corpus entries) | green |

### 6.1 New gate: NFR-MNT-03 diagnostic contract (`compiler/nexa/tests/diagnostic_contract.rs`)

No mechanical NFR-MNT-03 check existed. Individual suites assert *which* code
fires; nothing asserted that a diagnostic is *well-formed*. The new test drives
eight corpus entries (lexer ×2, parser, unknown name, type mismatch,
non-exhaustive match, borrowed-payload-as-owned, multi-error unit) through
`parse` + `analyze_full` and requires, for every emitted diagnostic:

* code = `E` + exactly four ASCII digits;
* non-empty single-line summary, no control characters, no stray whitespace;
* primary span present, resolvable in the `SourceMap`, inside the file, on
  UTF-8 scalar boundaries, projecting to **1-based** line/column
  (`docs/compiler/SOURCE_SPANS.md`);
* optional secondary labels, notes and typed fixes equally well-formed;
* human `render` carries the code, the summary and the `line:column`
  projection; the JSON envelope carries `file`, `start_byte`, `end_byte`,
  `line`, `column` (the NFR's "file, byte offset, 1-based line/col" triple);
* the same input produces the same codes and the same envelopes twice
  (`ERROR_SEMANTICS.md` determinism).

Measured on the current tree: **19 errors across 8 entries**, all conforming.

**Recorded observation (not a defect, no claim changed):** the human-readable
`render` projects `line:column` only; file and byte offsets live in the JSON
envelope (schema v1). NFR-MNT-03's "file, byte offset" is therefore satisfied in
the machine form that agents and the LSP consume. No document in the tree claims
the human line contains the byte offset (`ERROR_SEMANTICS.md` §"Compiler
diagnostics use JSON schema v1" is the normative statement), so this is
recorded as an interface note rather than a finding — changing the human format
would alter golden output across the suite for no requirement.

### 6.2 New gate: build-cache invalidation end-to-end (`compiler/nexa/tests/build_cache_cli.rs`)

The tree had unit tests for the content-addressed store but nothing proved the
*user-visible* behaviour. The new test scaffolds a package, isolates the cache
with `NEXA_CACHE_DIR`, and asserts, in one flow:

1. cold build → `built …` with **no** `(cached)`;
2. unchanged rebuild → `(cached)`;
3. edited source → no `(cached)`, **and the rebuilt binary prints the new
   string** (proving the artifact is not stale);
4. second edit → miss; revert to the first edit → **hit** — invalidation is
   content-addressed, not mtime- or order-based;
5. `--no-cache` → never `(cached)`.

That sequence is the concrete meaning of "incremental cache invalidation" for
this compiler; it is asserted at the CLI boundary, where a user would notice a
regression.

### 6.3 What W3 evidence does *not* cover

* No formal verification of sema/HIR/MIR; the verifier tests constrain codegen
  acceptance, they do not prove soundness.
* Determinism is same-host, same-toolchain repeatability (12C's R3 caveat
  stands: this is not independent-host reproducibility).
* `nexa debug` is **Stage D1**: capability status only; DAP is not implemented
  and fails with `E0847`. Nothing in this section upgrades that (PD-1).

## 7. 12E-1 item 4 — Runtime reliability (W4) evidence

Plan §5.4 item 4 lists seven dimensions and one honesty requirement. Each is
mapped to an executed test; nothing below is inferred from design text.

| Dimension | Tests executed in 12E (green) |
|---|---|
| **Shutdown** | `nexa-http` `graceful_shutdown_drains_an_in_flight_request`; `nexa-async` `shutdown_cancels_pending_tasks_and_reports_leaks_as_zero`, `shutdown_then_spawn_is_refused`, `scope_cancels_and_drains_its_members`; `nexa-net` `shutdown_flag_stops_accepting` |
| **Cancellation** | `nexa-async` `abort_cancels_a_running_task`, `cancellation_token_is_observable_inside_a_task`, `dropping_a_scope_cancels_its_members`, `cancel::tests::*` (5), `dropping_the_receiver_closes_the_channel_and_wakes_the_sender` |
| **Timeouts** | `nexa-http` `a_slow_client_is_disconnected_by_the_read_deadline`; `nexa-net` `read_timeout_is_enforced`, `udp_roundtrip_and_timeout`; `nexa-async` `timeout_reports_elapsed_without_cancelling_the_task`, `sleep_respects_its_deadline`; `nexa-db` `an_exhausted_pool_times_out_instead_of_blocking_forever` |
| **Network failure** | `nexa-net` `connection_refused_is_classified`; `nexa-http` `a_client_that_disappears_mid_request_does_not_kill_a_worker`, `connections_beyond_the_queue_are_refused_but_the_server_survives`, `garbage_input_is_rejected_without_panicking`, `request_smuggling_attempts_are_refused` |
| **DB failure** | `nexa-db` `a_broken_connection_is_not_returned_to_the_pool`, `a_file_that_is_not_a_database_is_reported_as_such`, `a_database_ahead_of_the_binary_is_refused`, `a_missing_file_is_not_created_when_creation_is_disabled`, `a_read_only_connection_refuses_writes`, `transactions_commit_atomically_and_roll_back_on_drop`, `constraint_violations_are_classified`, `sql_injection_payloads_stay_data` |
| **Error propagation** | `nexa-net` `error::tests::io_error_keeps_the_source`, `io_kinds_map_to_the_network_vocabulary`, `retryable_classification`; `nexa-http` `handler_errors_become_problem_json`, `error_responses_are_problem_json_and_leak_nothing`, `async_handlers_without_a_runtime_fail_loudly`; `nexa-async` `blocking_pool_panics_become_join_errors`, `panicking_task_is_isolated_and_reported` |
| **Load / leak soak** | `nexa-http` `file_descriptors_and_threads_do_not_leak_across_a_thousand_requests` (**run up to 100,000 requests, §7.3**); `nexa-net` `many_sequential_connections_do_not_leak`, `ledger_counts_sockets_and_returns_to_zero` |
| **Graceful degradation** | `nexa-http` `upgraded_builder_rejects_invalid_configuration`, `a_response_larger_than_the_body_cap_is_served_and_a_request_above_it_is_refused`, `the_per_connection_request_cap_is_enforced` |

Suite totals actually executed (1.97.0): `nexa-http` **3 targets / 76 tests**,
`nexa-async` **3 / 53**, `nexa-db` **2 / 21**, `nexa-net` **2 / 13** — **0
failed** everywhere.

### 7.1 Deadlock detection — explicit non-claim

The plan says deadlock detection "is not generally available; state that
explicitly". Stated: **there is no general deadlock detector.**

What exists is narrower: `nexa-async` keeps a task/`Mutex` **wait ledger** and
detects *its own* cycles (`deadlock::tests::{self_wait_is_detected,
two_task_cycle_is_detected, acyclic_chain_is_allowed, edges_are_removed_on_drop}`,
`join_cycle_is_detected_instead_of_hanging`,
`self_deadlock_on_the_async_mutex_is_reported`). That covers waits expressed as
Nexa async task/mutex edges. It does **not** cover OS-thread mutex cycles,
blocking-I/O interleavings, SQLite internal locking, or cross-process waits — and
no test asserts those are detected.

### 7.2 What the reliability evidence does not mean

* These are **single-host, single-process, debug-profile** runs against
  `/proc`-based fd/thread accounting on Linux. No macOS/Windows runner exists
  (PD-9), so nothing here is a cross-platform reliability claim.
* No throughput, latency or memory target is derived from this section — that
  is 12F's job, under its own profile labels (PD-12).
* "No leak **in 100,020 requests**" is a bounded observation, not a proof of
  absence; RSS growth was deliberately not asserted because a threaded server's
  allocator behaviour makes it noisy at this scale (a threshold would be flaky,
  and a flaky gate gets disabled).

### 7.3 Bounded leak soak — recorded run

The soak previously hardcoded 1,000 requests. It now reads
`NEXA_SOAK_REQUESTS` (default **1,000**, capped at 200,000, unparsable values
fall back to the default), so a release-evidence run can be longer without a
code change, and CI keeps its original cost. Nothing else about the test
changed: same warm-up, same fd/thread bounds (`+8` descriptors, `+2` threads),
same `in_flight == 0` assertion, same `requests == completed` accounting. The
iteration count and the measured fd/thread numbers are now printed, so a run is
self-documenting.

| Run | Iterations | Duration | Result |
|---|---|---|---|
| default (CI parity) | 1,000 + 20 warm-up | 0.21 s (whole 7-test reliability suite) | pass |
| bounded soak | 20,000 + 20 | **2.69 s** | pass |
| bounded soak (recorded) | 100,000 + 20 | **13.22 s** | pass — `fds=8->8 threads=7->7`, `in_flight=0`, `requests == completed == 100020` |

### 7.4 Rust-side runtime coverage note

`runtime/nexa-ui` ABI smoke suites (5 files, 6 tests) run generated-C handlers,
pins, schedules and spawns under ASan+UBSan with leak checking enabled; they are
counted in §5, not here, because they exercise the UI ABI rather than the HTTP/
async/DB/network runtime.

## 8. 12E-2 — `BLOCKED-PD-11` (not attempted)

Plan §5.4 states 12E-2 verbatim as:

> **12E-2 (fixes; BLOCKED until an explicit freeze-lift or ADR authorization
> per ADR-0034 and `CORE_DEBT_PLAN.md` step 0):** P0.1 enum match, P1.1 partial
> moves, and any sema/HIR/MIR change. Each fix: regression test, exact-drop
> counters, ASan/UBSan/LSan evidence, and the full test baseline.

The §9 gate row is equally explicit: "Freeze-lift not granted → remains BLOCKED
(B-1)". PD-11 records that no freeze-lift is authorized in Phase 12, and the
owner's brief for this session repeats it. **No 12E-2 work was attempted and no
frozen file was opened for editing** (`git diff --stat -- compiler/nexa-parser
compiler/nexa-sema compiler/nexa-hir` is empty for the whole 12E branch delta).

What 12E-2 *would* have to deliver, so the next session does not have to
rediscover it (`CORE_DEBT_PLAN.md` §4 steps 1–4):

| Would-be fix | Why it needs frozen code | Gate it must clear |
|---|---|---|
| P0.1 **general** enum match ownership (user enums, nested payloads) | sema/HIR must carry ownership mode per binding (HIR patterns lack the field today), MIR must model move paths instead of local-level init | ASan/UBSan/LSan + exact drops on the enum matrix; unsupported shapes still diagnosed |
| P1.1 **general** partial moves (dynamic index, deref, borrowed places) | MIR `FlowState`/`step_operand` move-path model | verifier negatives + aggregate matrix; unsupported shapes still fail closed |
| P0.2 / P0.3 follow-ons (ordinary closure parameters, non-one-shot environments) | lowering changes in MIR/HIR | per-item exact-drop counters; runtime-owned cases must stay runtime-owned |
| Any sema/HIR/MIR ownership change at all | it is the freeze itself | PD-11 freeze-lift with an exact allowed-file list (ADR-0034 step 0) |

**Consequence for status:** B-1 remains open, the bounded contracts of §4 remain
the claim boundary, and 12H cannot close the safe-subset memory-safety item
beyond PD-2's wording. Nothing in 12E narrows that.

## 9. 12B / 12C / 12D leftovers — status after 12E

| Leftover | Assigned to | 12E status |
|---|---|---|
| `deny.toml` "unmaintained" ignores with 2027-12-25 expiry (12B) | 12D | done in 12D; 12E verified the file is unchanged and Release Gates `supply-chain` is green |
| Studio localhost flake (12B) | 12D | fixed in 12D with 2 regression tests; 12E re-ran `studio_l3_cli` green in both baselines |
| **F-12D-04** frozen-parser nesting depth | 12E (owner decision) | **owner decision recorded (PD-14, §2.1)**: stays Medium; premise corrected (abort, not diagnostic); escalation trigger recorded. No code change — PD-11. |
| F-12D-03: 16 crates without `#![forbid(unsafe_code)]` | 12H (documentation of posture) | untouched; inventory gate still green at 87 sites / 36 crates |
| F-12D-06: TLS/DB fuzzing deferred | 12E? — **no**: plan §5.3 assigned the fuzz scope to 12D; 12E took no fuzz work | unchanged, deferred (documented in 12D §9) |
| F-12D-07/F-12D-08: accepted Info items | — | unchanged |
| Android 9G API-35 emulator input flake | **12G** | not touched (§2.2) |
| Sanitizer **CI** job (plan §5.2 item 3, "see 12E") | 12C wired it | verified present: Release Gates `sanitizers` runs `cargo test --locked --offline -p nexa-codegen-c` on 1.100.1 with `detect_leaks=1`; 12E added only the *suppression inventory* gate beside it |
| **`OQ-EDT-01`** (`nexa fmt` comment preservation) | register lists "12B (root cause), 12E/12C (fix)" | **stays OPEN.** Plan §5.4 does not include formatter work in 12E-1/-2, and the owner constraint forbids resolving OQs not explicitly assigned here. PD-10's fail-closed refusal (12B) remains the mitigation; a preserving fix needs an explicit assignment. |
| Cargo-deny / SBOM / reproducibility jobs | 12C | green; 12E ran nothing that touches them and changed no lockfile |

## 10. Tests: before → after

| Suite | 12D head (`42b68f0`) | 12E head | Delta |
|---|---|---|---|
| 1.97.0 `--workspace --lib --tests` | 1,245 passed / 0 failed / **126 targets** | **1,248 / 0 / 128** | **+3 tests, +2 targets** |
| 1.100.1 `--workspace` (incl. doctests) | 1,315 / 0 / **162 targets** | **1,318 / 0 / 164** | +3 tests, +2 targets |

The +3 are exactly the new gates: `diagnostic_contract` (2) and
`build_cache_cli` (1). **No test was weakened, deleted, ignored or re-scoped.**
`reliability.rs` gained a default-identical iteration knob (§7.3) and extra
`eprintln!` output; its assertions are unchanged.

Non-Rust evidence added: `tools/verify/test_sanitizer_evidence.py` **9/9** green,
`python3 tools/verify/sanitizer_evidence.py --check` green, `nexa-codegen-c` 186
tests green, runtime crates 163 tests green (§7).

## 11. Commits (Hard Gate rule 5: each step carries code/tests/docs + its report section)

| Commit | Content |
|---|---|
| `c45f70c` | PD-14 owner decision + premise correction (docs only) + 12E report §1–§3 |
| `88ddc0b` | Core-debt matrix (§4) + gated LSan inventory: `tools/verify/sanitizer_evidence.py`, baseline, `docs/release/SANITIZER_EVIDENCE.md`, 9 self-tests, CI step (§5) |
| `c64a3b2` | Compiler-correctness evidence (§6) + NFR-MNT-03 gate `diagnostic_contract.rs` + cache-invalidation gate `build_cache_cli.rs` |
| `d8681de` | Runtime-reliability evidence (§7) + bounded-soak configurability with the recorded 100,020-request run |
| `f226cde` | Status, 12E-2 blocking, leftovers, tests, gates, handoff (§8–§13) |
| `e0ec62e` | CI evidence for all five heads (§12.1.1) |

## 12. Gates, limitations and non-claims

### 12.1 Gate table (run at the 12E head, 1.97.0 unless stated)

| Gate | Command | Result |
|---|---|---|
| Full test baseline (MSRV) | `cargo test --offline --workspace --lib --tests` | 1,248 / 0 failed / 128 targets |
| Full test baseline (CI parity + doctests) | 1.100.1 `cargo test --offline --workspace` | 1,318 / 0 failed / 164 targets |
| Scoped rustfmt (33 crates, excludes `vendor/` + frozen `nexa-parser`/`nexa-sema`/`nexa-hir`) | `cargo fmt -p … -- --check` | clean |
| Clippy | `cargo clippy --offline --workspace --all-targets -- -D warnings` | clean (18 s) |
| Sanitizer harnesses | `cargo test -p nexa-codegen-c --lib --tests` | 186 / 0 failed |
| LSan-suppression gate | `tools/verify/sanitizer_evidence.py --check` + self-test | green, 9/9 |
| Unsafe inventory (12D) | `tools/security/unsafe_inventory.py --check` + self-test | green, 87 sites / 36 crates, 17/17 |
| Frozen-stage diff | `git diff --stat -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir` | empty |
| Dependency/lockfile diff | `git diff --stat -- Cargo.toml Cargo.lock` | empty (no new deps) |

### 12.1.1 CI evidence (GitHub Actions, `mkl745/Nexa`, branch `arena/7debe82d-nexa`)

Every 12E head ran the full workflow set (push **and** pull_request) green:

| Head | Commit content | Nexa CI | Nexa Release Gates | Android 9G |
|---|---|---|---|---|
| `c45f70c` | PD-14 docs + report §1–§3 | success | success | success |
| `88ddc0b` | matrix + LSan inventory gate + CI step | success | success | success |
| `c64a3b2` | W3 evidence + 2 new test gates | success | success | success |
| `d8681de` | W4 evidence + bounded soak | success | success | success |
| `f226cde` | status/gates/handoff sections | success | success | success |

Notes, stated rather than implied:

* The **Release Gates `sanitizers` job** is the CI half of §5: it runs
  `cargo test --locked --offline -p nexa-codegen-c` on 1.100.1 with
  `ASAN_OPTIONS=detect_leaks=1`. It is green on every head above.
* The new **LSan-suppression gate** runs in the Docs job on every head from
  `88ddc0b` on; a deliberately unlisted suppression fails it (proven by the
  9 self-tests, not by breaking CI to demonstrate).
* **Android 9G passed on all five 12E heads**, including on `pull_request`
  events. That is consistent with the 12D conclusion (§10.4 there) that the
  single API-35 failure was an `adb`-input timing flake; the flake-stability
  item still belongs to 12G, and 12E still makes **no** Android claim.
* Local gates (§12.1) were run on this sandbox; CI's runner is the authority
  for the 1.100.1 numbers.

### 12.2 Gate conclusion

Every 12E-1 gate is met. 12E-2's gate is **not met and not attempted** — it is
blocked by PD-11, which is the planned outcome, not a failure of this session.

### 12.3 Unverifiable here (carried forward verbatim, not softened)

* **clang/LLVM sanitizer matrix** — clang is absent; only gcc 12 ASan/UBSan/LSan
  ran, locally and in CI's Ubuntu runner (not this sandbox).
* **valgrind / thread sanitizer** — not installed; no TSAN coverage exists.
* **Windows / macOS sanitizer and runtime runs** — PD-9 blocked; no runner.
* **General deadlock detection** — does not exist (§7.1).
* **Independent-host reproducibility** — 12C R3 still applies.
* **ASan/UBSan at scale** (full UI/event soak under sanitizers) — the C fixtures
  are unit-scale; no long-running sanitized soak exists.
* **Formal ownership soundness** — not claimed, not achievable here.

### 12.4 Preserved OPEN items

`OQ-PKG-01`, `OQ-REG-01`, `OQ-REG-02`, `OQ-EDT-01`, `OQ-CMP-01`, `OQ-CMP-02`,
`OQ-ALLOC-01`, `OQ-PLG-02`, `OQ-PRV-04` — **all still OPEN**. 12E resolved
nothing (`OQ-PKG-02` was resolved by PD-13 in 12D and is untouched here).
`BLOCKED-PD-3`, `BLOCKED-PD-9`, `BLOCKED-PD-11` unchanged.

### 12.5 Non-claims

No RC. No certification. No "fuzz-hardened front end" claim (F-12D-04 alive). No
general ownership-soundness claim (B-1 alive). No device, macOS or Windows
verification. No performance target met or compared (that is 12F, and PD-12
forbids substituting the sandbox profile). No claim about Flutter/Kotlin parity.

## 13. Handoff to 12F

1. **Nothing in 12E blocks 12F.** 12F is measurement under PD-12's `SB-2C4G`
   label; the 12E gates it can assume green are the two baselines (1,248 / 1,318)
   and the sanitizer/unfenced-`unsafe` inventories.
2. **Do not re-run the 100,000-request soak inside 12F's measurement window** —
   it is a correctness soak, not a benchmark, and would contaminate timings.
   `NEXA_SOAK_REQUESTS` defaults to 1,000 for CI; leave it.
3. **Carry these to 12H:** B-1 open (12E-2 `BLOCKED-PD-11`); F-12D-04 Medium with
   PD-14's escalation trigger; `OQ-EDT-01` still OPEN and *not* covered by 12E.
4. **Carry these to 12G:** the Android 9G emulator input flake, unchanged.
5. If a future session is authorized to do 12E-2, §8's table is the required
   scope and gate per fix; nothing else in the frozen front end is implied.
