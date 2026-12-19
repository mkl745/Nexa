# Phase 09 9B.6a-spec Report — Resolve Q1–Q3 (composed props and the empty pager)

**Status: PARTIAL.** Q1 and Q3 are resolved in the spec and enforced in code and
tests. Q2 has a decided spec rule, but its implementation is BLOCKED on a runtime
change (node pinning). So 9B.6a is **not yet complete for every sync composed
shape**. It is complete for scalar, `Copy`, literal `str`, and `take Handler`
children. The non-Copy `take` and `children` child-only render is still open
(§6). 9B.5b has not been started.

Date: 2026-12-19. Branch `arena/ff995e4a-nexa`. Base `0b6cfb8` (9B.6a-fix).

## 1. Pre-conditions and environment

- **Repository state.** The local clone was at `a6e84fa` with the 9B.6a-fix
  work present as uncommitted changes. The remote branch was at `0b6cfb8`, with
  identical content. I fetched it and moved the branch with a mixed reset. The
  working tree was unchanged. After the reset the status was clean.
- **Toolchain.** `arena-rust-toolchain==1.97.0` installed from PyPI into `/tmp`.
  The installer expects a fourth data package that does not exist for this
  version. The three present parts form the complete archive (part 3 is the
  shorter last chunk). I combined them, decompressed them with the `zstandard`
  package from PyPI, and extracted the tarball. The result is
  `/tmp/arena-rust-installed/prefix/prefix/bin` (rustc, cargo, rustfmt 1.97.0).
  `rustdoc` is absent, so doctests cannot run.
- **Pre-condition: non-doc aggregate 776 / 0 / 1 across 71 binaries.** Measured
  in `/tmp/s/spec_baseline.log`: 776 passed, 0 failed, 1 ignored, 71 binaries.
  Met. The exit status 101 comes from the 28 rustdoc-limited doctest targets.

## 2. Decisions

The recommended decisions in the brief were accepted with one refinement and one
recorded consequence. Full text: ADR-0021.

**Q1 — `borrow` across element sites (accepted, with a refinement).**
A `borrow` argument at an element site must be stored by value in the child:

- a scalar or `Copy` value (stored in the child's env);
- a `str` whose value is a string literal (static bytes), stored as its `nx_str`.

Anything else is rejected with **E0412** at the element call. This covers
non-Copy values, views of caller temporaries or locals, and forwarded `borrow`
properties. The **refinement** is that string literals are exempt. The brief's
rule did not mention them, but they are the common case and are safe. A
literal is recognised by a single-assignment analysis in the MIR, which follows
`Use` copies. So `let t = "x"` counts as a literal.

**Q2 — `take` and `children` on a child-only render (rule accepted; implementation
BLOCKED).** Moved into child-instance storage at delivery, retained across
child-only renders, replaced on parent re-delivery, dropped at unmount after the
task scope drains. Node handles held there are pinned. See §6 for why this cannot
be a small change.

**Q3 — empty pager (accepted).** The guard is corrected to
`page_count > 0 && page >= page_count` in both forms. At count 0 the Pager
renders `No pages` and performs no write. The page value is kept and clamped at
the first non-empty update. W1002 stays optional.

**Consequence to confirm.** Forwarding a non-Copy `borrow` property to a child is
now rejected. Such code must use `take`. The V-01 and V-12 samples are root
components, host-entered, so they are unaffected.

## 3. Spec updates

| Document | Change |
|---|---|
| `docs/ui/UI_LANGUAGE.md` §4.2 | Q1 rule (borrow across element sites, literal exemption, E0412). |
| `docs/ui/UI_LANGUAGE.md` §4.3 | Q2 rule (take and children storage, pinning, BLOCKED status). |
| `docs/ui/UI_LANGUAGE.md` §8.5 | Guard rule for collections (non-empty condition, empty branch performs no write). |
| `docs/ui/UI_LANGUAGE.md` §6.8, V-13 (Compact and Pro), §10 | Corrected guard in every copy; V-13 empty-collection paragraph. |
| `docs/ui/UI_LANGUAGE.md` §9.6 | New row: E0412 at element call, enforced by the generated-C backend today; sema element-site check is a follow-up. |
| `docs/ui/STATE_MODEL.md` §5.4 (new) | Normative composed-prop rules 1–4; §11 cross-reference. |
| `docs/decisions/ADR-0021-…md` (new) | Decision, alternatives, consequences, revisit criteria. Index updated. |
| `docs/release/KNOWN_LIMITATIONS.md` | Composition section rewritten: Q1 and Q3 resolved, Q2 open, literal analysis. |
| `docs/runtime/RUNTIME_API.md` | 9B.6a-spec composed-props paragraph. No public API change. |

The V-13 guard was also corrected in the fixtures
`compiler/nexa-hir/tests/fixtures/ui/v13_pager_{compact,pro}.nx`, the parser
test `ui_pro.rs`, and the sema test `ui_semantic.rs`. These copies embed the
sample text. Only the guard text changed, not the assertions.

OQ-UI-20 and OQ-UI-21 stay OPEN. No parser, sema, HIR, or MIR code changed.
The new check and helper only read the MIR, and they live in the generated-C
backend. No Core, 9B.1g, or async code was touched.

## 4. Code changes

`compiler/nexa-codegen-c/src/emit.rs`:

- `borrow_prop_storable(inner)`: scalar, or `Copy` and not a `Ref`, `Str`, or
  handler.
- `is_str_literal_arg(caller, arg)`: bounded walk of single-assignment `Use`
  copies from the argument to a `str` constant. A parameter, a call result, or a
  local with several definitions is not a literal.
- `check_composed_borrow_args()`: for each direct call to a user component, each
  property of type `Ref(inner)` must satisfy `borrow_prop_storable`. Each property
  of type `Str` must be a literal. Otherwise the call reports **E0412** at the
  call's span. Called in `emit_c11` before `emit_program`.
- `composed_shape`: `Ref(inner)` storable props are stored by pointer into the env
  (existing path). `Str` props are stored by value (`nx_str`), which is valid
  because the check has already verified they are literals.

`compiler/nexa-codegen-c/tests/sync_reactive_e2e.rs`:

- `emit_server_c` now delegates to `emit_server_result`, which returns the
  rendered diagnostics on failure. The rest of the pipeline is shared.
- The test-only `pager_guarded` clamp and its test are removed. The corrected
  verbatim sample replaces them.

## 5. Tests

ASan+LSan harness, `--test-threads=1`. `sync_reactive_e2e`: **16 passed, 0 failed,
0 ignored** (was 10 / 1 ignored).

| Requirement | Test | Result |
|---|---|---|
| Q3: corrected V-13 at count 0 settles on `No pages` with no write and no runaway | `v13_pager_verbatim_zero_count_settles_on_no_pages_without_write` | pass (new) |
| Q3: the previous wording still reaches the §8.5 runaway diagnostic | `v13_pager_previous_wording_at_zero_count_is_diagnosed_as_runaway` | pass (replaces the old zero-count test) |
| Q1 positive: literal `borrow str` child re-renders alone on its own write | `composed_borrow_str_literal_child_rerenders_on_self_write` | pass (was `#[ignore]`d) |
| Q1 positive: `let`-bound literal is accepted | `composed_borrow_str_let_bound_literal_is_accepted` | pass (new, compile only) |
| Q1 negative: forwarded `borrow str` is rejected with E0412 | `composed_forwarded_borrow_str_prop_is_rejected_e0412` | pass (new) |
| Q1 negative: non-Copy struct borrow is rejected with E0412 | `composed_non_copy_struct_borrow_is_rejected_e0412` | pass (new) |
| Q1 positive: `Copy` aggregate borrow is stored by value and re-renders alone | `composed_copy_struct_borrow_child_rerenders_on_self_write` | pass (new); also asserts the env holds `Dot` by value in the generated C |
| Q2: child-only render with `take children` reports the documented runaway (BLOCKED) | `composed_take_children_child_only_render_is_blocked_runaway_pending_q2` | pass (new); pins the gap until pinning lands |
| Regression: scalar composed child, clean sibling, composed Pager, `take Handler` | `composed_child_self_write_…`, `composed_clean_sibling_…`, `composed_pager_under_host_…` | pass, unchanged |
| Regression: V-01, V-12 (root), V-13 next/prev, count change, two writes | existing tests | pass, assertions unchanged |

Other targets run after the change: `native_tests` 36, `schedule_execution` 2,
`ui_run_e2e` 1, `state_enum_gate` 23. All pass.

**Full workspace** (`/tmp/s/spec_final.log`): **782 passed, 0 failed, 0 ignored,
71 binaries.** Delta from the 776 / 0 / 1 baseline: +6 passing. The ignored test
is now active, the zero-count test is split into two, and five new tests were
added. The exit status 101 comes from the same 28 rustdoc-limited doctest
targets.

Formatting: `sync_reactive_e2e.rs` is clean under `rustfmt --check`.
`emit.rs` has the same three pre-existing rustfmt differences as before (lines 398,
496, 692), which are outside this change.

## 6. Remaining gaps

1. **Q2 implementation is BLOCKED.** A child-only render of a component with a
   non-Copy `take` property or `children` still reports the §5.3 runaway. The
   exact change needed (runtime, not frozen-stage) is:
   - a per-node pin count, with `nx_ui_node_pin` and `nx_ui_node_unpin`;
   - the detached-node sweep in `nx_ui_schedule_execute` must skip pinned nodes;
   - an unpin that reaches zero, and is not in the committed tree, frees the node;
   - unpins from a parent re-delivery must be deferred until after that parent's
     commit, because the old tree is still live until then;
   - the thunk must pass a copy of the handle list to each render, because the
     body consumes its `Vec`.
   I did not implement this. It touches node lifetime in the commit path, which
   is outside a "minimal alignment" step, and it needs its own tests and review.
2. **Sema element-site check is a follow-up.** E0412 is enforced in the
   generated-C backend. The spec names sema as the proper home, but sema is frozen
   for this step.
3. **Literal analysis is MIR-level.** A literal is recognised only through
   single-assignment `Use` copies. Sema's knowledge of static lifetimes is not
   used.
4. **Copy aggregates are stored by value on the code path and tested once** (the
   `Dot` struct). Copy scalars are covered by the existing composed tests.
5. **Hook follow-up renders are applied at the next input tick** (OQ-UI-21, still
   OPEN; unchanged).

## 7. Handoff

- **Is 9B.6a complete for sync composed shapes?** Partly. Complete for scalar,
  `Copy`, literal `str`, and `take Handler` children, and for the V-13 Pager with
  the corrected guard. **Not complete** for a child-only render of a component with
  a non-Copy `take` property or `children` (Q2). That needs the node-pinning
  change in §6.1, which has not been made.
- **Is 9B.5b next?** Per the plan, 9B.5b comes next. The Q2 gap does not block
  9B.5b's own work (async state and `ui::spawn`), which does not use composed
  `take` children. It does affect 9B.6b, which covers composed async tests. My
  recommendation: decide whether to implement pinning before 9B.6b, and leave 9B.5b
  unblocked.
- **Decision needed from you:** whether Q2 (node pinning) is a prerequisite
  before 9B.6b, or a known limitation to carry forward. I have not started 9B.5b
  or 9B.6b.
- **Baseline for the next step:** non-doc **782 / 0 / 0 ignored, 71 binaries**
  (`/tmp/s/spec_final.log`). Doctests remain rustdoc-limited.
