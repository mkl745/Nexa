# Phase 09 9B.6a-fix Report — Composed component scheduling and prop lifetime

**Status: PARTIAL, with BLOCKED items. 9B.6a is complete for composed children
whose properties are scalars (by value or `borrow`) or `take Handler<E>`. It is
not complete for the other composed shapes, which are blocked on three spec
decisions (§5). 9B.5b remains the next step; it has not been started.**

## 1. Pre-conditions and baseline

- Branch `arena/ff995e4a-nexa`, base HEAD 9edde48 (9B.6a).
- Toolchain: Rust 1.97.0 from the `arena-rust-toolchain` wheels in `/tmp` (still
  present). No rustup. `rustdoc` is absent, so doctests cannot run.
- Pre-condition: non-doc aggregate **774 passed / 0 failed / 1 ignored, 71
  binaries** (`/tmp/s/fix_baseline.log`), which matches the 9B.6a report. The
  exit status 101 comes from the same 28 doctest/rustdoc failures.
- Result after this step: **776 passed / 0 failed / 1 ignored, 71 binaries**
  (`/tmp/s/fix_final.log`). The same 28 doctest failures, with no other failures.
  Delta: +2 tests. The composed child test was un-ignored and rewritten, the
  composed Pager test was strengthened, and two new composition tests were added.
  The ignored count is still 1; it is now the `borrow str` child (§5).

## 2. Root causes

**RC1 — child components were never registered with the scheduler (defect).**
Generated code registered only the root (`nx_ui_component_register` inside
`nx_ui_run`). A child's own write dirtied it, but `nx_ui_schedule_execute` skips a
dirty entry with no live component record and does not clear its dirty flag. The
pending flag then stayed set and the frame loop reported `runaway update loop;
pending component ctx N`. This is also the cause of the runaway in the first
composed Host→Pager shape from 9B.6a: that shape included a `next` click on the
child, which is exactly this path. The earlier attribution to the stale pointer
was wrong (see RC3).

**RC2 — a committed child was bound to its parent's root (defect, found while
fixing RC1).** The commit-trace loop in `nx_ui_schedule_execute` bound every
component committed during a render to the scheduled entry's node. A child
rendered inside a parent was therefore recorded against the parent's root. A
child-only re-render would then have replaced the parent's root. Fixed: each
committed child is bound to the topmost node it owns; the scheduled root remains
the fallback only when the child built no node of its own (wrapper case).

**RC3 — a `borrow` prop of a child referred to the parent's render frame (latent
hazard, confirmed by code inspection, not reproduced).** The parent passed
`&_lN` (a render-local) as `const int32_t *page_count`. The child's `on update`
hook closure stored that pointer (`.f0 = _l2`) and dereferenced it after the
parent's render had returned. The hazard is real by construction. The 9B.6a
claim that it caused the runaway is withdrawn (RC1 explains it). The stale read
was never observed. gcc 12 has no use-after-return detector and no clang is
present, so no sanitizer run exercised it. With the composed path enabled, the
scalar `borrow` case no longer uses a parent-frame pointer (§3).

**RC4 — verbatim V-13 at `page_count == 0` does not terminate (spec gap, not a
codegen defect).** The update guard `page >= page_count` evaluates to `0 >= 0`,
and `set` always marks dirty (STATE_MODEL §3.2), so each tick re-dirties the
Pager. §8.5 and the V-13 text claim the loop terminates because "the condition
becomes false". That holds only for `page_count >= 1`. The runtime reports the
§5.3 runaway diagnostic, which is the behavior the spec requires for a
non-terminating hook. This is a BLOCKED spec question (§5, Q3).

## 3. Fix (what changed)

**Runtime (`runtime/nexa-ui/nxr_ui.{h,c}`, additive C ABI):**
- `void *nx_ui_component_env(nx_ui_component_id ctx)`: returns the stable address
  of the component's registered env copy (NULL if unregistered).
- `nx_ui_schedule_execute`: committed children are bound to their own topmost
  node (RC2 fix).

**Codegen (`compiler/nexa-codegen-c/src/emit.rs`; MIR, HIR, sema, and parser
untouched this step):**
- *Composed shape.* A component is composed when every property is a scalar
  (`Value`), a `borrow` of a scalar (`Pointer`), or a `take Handler<E>`
  (`Handler`), and its return is `uint64_t` (`ui::Node`). Any other property kind
  keeps the direct call.
- *Env, thunk, drop glue per composed component.* An env struct holds the
  properties. The render thunk `nx_cr_F(ctx, env)` unpacks them and calls the
  component function: `Pointer` fields are passed as `&env->fI` (pointing into
  runtime-owned storage), `Handler` fields are passed as
  `nx_ui_handler_retain(env->fI)` (each render gets its own reference). The drop
  glue `nx_cd_F` releases the handler references. A zero-property component has a
  1-byte pad so the env is always non-NULL.
- *Call site.* A direct call to a composed component becomes: build the env from
  the evaluated arguments (`Pointer` deref by value, `Value` and `Handler` moved
  in), `nx_ui_component_register(ctx, nx_cr_F, nx_cd_F, &env, sizeof env)`, then
  `nx_cr_F(ctx, nx_ui_component_env(ctx))`. Re-registering replaces the env and
  releases the previous one.

**Interpretation to confirm.** A `borrow` scalar is stored by value and refreshed
at each parent render. I read this as observationally equal to a shared view
refreshed on each parent commit (§8.3: "observes the *current* props"; §6.6: a
prop changes only through the parent re-rendering). If the user prefers a
different reading, the change is local to the emitter.

## 4. Test results

`compiler/nexa-codegen-c/tests/sync_reactive_e2e.rs`, ASan+LSan (the sanitized
build is used; the link probe succeeds here), `--test-threads=1`. Each frame
trace also asserts `DIRTY n` (the scheduler's pending-dirty count at the input
boundary).

| Requirement | Test | Result |
|---|---|---|
| Child writes its own state; only the child renders; parent does not; state updates | `composed_child_self_write_rerenders_only_the_child_and_keeps_state` | pass |
| Parent write re-renders parent and child; child state preserved (identity §4.6) | same test, step 2 | pass |
| No runaway; dirty flag cleared at every input boundary | same test (`DIRTY 0` each frame) | pass |
| Clean sibling and clean parent get zero renders (§11.3–11.4) | `composed_clean_sibling_gets_zero_renders` | pass |
| Composed Host→Pager: child-only `next`; parent `less` changes `page_count`; update hook reads the current borrowed count and clamps | `composed_pager_under_host_reads_current_borrowed_prop_in_update_hook` | pass |
| Verbatim V-01 / V-12 / V-13 (count ≥1, next/prev, count change, coalescing, guarded deviation) | the existing tests | pass, unchanged assertions |
| Verbatim V-13 at count 0: runaway is diagnosed | `v13_pager_verbatim_zero_count_runs_away_and_is_diagnosed` | pass (diagnosis; see §5 Q3) |
| Counter e2e; V-01 schedule; native tests | `ui_run_e2e`, `schedule_execution`, `native_tests` | pass |
| Composed child with `borrow str` prop re-renders on self-write | `composed_child_with_borrow_str_prop_rerenders_on_self_write` | **ignored**: fails with the runaway diagnostic (verified) |

Experiment (reverted): disabling the composed path makes the child's own `next`
click fail to re-render the Pager, which confirms that registration (RC1) is what
enables the child-only render.

**Frame-tick note.** `nx_ui_run` performs one schedule tick per pump-served
input. A hook write made during a tick is drained at the next input or when the
pump ends, so the clamp in the Pager test is pending at the `less` frame and
applied at the following no-op frame (asserted explicitly). This is the existing
run-loop contract; OQ-UI-21 stays OPEN.

## 5. Blocked items (exact questions)

The composed shapes below keep the direct call, so a self-write reports the
runaway diagnostic. They are not "made safe" by any claim here.

- **Q1 — non-Copy `borrow` props (for example `borrow str`, `borrow Vec<T>`).**
  §4.2 says a borrow lasts for the call. §8.2 says hooks read `borrow` props
  directly, and §8.3 says `on update` observes the current props. A child's hook
  reading a non-Copy borrow after the parent frame returns therefore needs either
  (a) a per-instance copy of the value (bytes for `str`; a deep clone for `Vec`),
  (b) a sema rule rejecting the combination (frozen stage: BLOCKED for this step),
  or (c) keeping the pointer, with a documented lifetime rule. Which one?
- **Q2 — non-Copy `take` props and `children`.** A child-only re-render must
  re-supply its props, but a `take Vec<…>` or `children` value is consumed by the
  render. The spec defines no re-delivery rule. Choose: (a) clone props at
  delivery (needs a Clone rule for child arguments), (b) store child nodes and
  define a re-attach rule, or (c) forbid child-only re-render for such children,
  which violates §5.1.
- **Q3 — V-13 at `page_count == 0`.** The verbatim sample does not terminate (§2
  RC4). Choose: (a) amend the V-13 hook to guard `page_count > 0` (the Pager
  text would change), (b) keep the verbatim sample and accept the §5.3 runaway
  diagnostic at count 0, or (c) define a same-value `set` in hooks as a no-op
  (this contradicts §3.2 and is not recommended). The guarded variant remains a
  test-only deviation.

Other open items:
- The V-01 composed case (`Toggle` with `borrow str` label and `children`) is
  covered by Q1 and Q2.
- Hook follow-up renders wait for the next input (OQ-UI-21, §4 frame-tick note).
- Use-after-return of a `borrow` prop is not sanitizer-verified (no detector in
  gcc 12, no clang). The scalar path stores the value, and the composed Pager test
  reads the current value after a parent change under ASan, which covers the
  heap-env replacement.

## 6. What was NOT done

- No 9B.5b and no async codegen. No `ui::__spawn`. No OQ resolution (OQ-UI-20 and
  OQ-UI-21 stay OPEN). No 9B.1g and no Core debts.
- No parser, sema, or HIR change. No MIR change this step (the 9B.6a
  `UiHandlerClone` change is unchanged).
- The `borrow str` and `children` composed shapes are not implemented (Q1, Q2).
- The V-13 verbatim sample is not made to terminate at count 0 (Q3).
- Doctests cannot run without rustdoc.

## 7. Handoff

- **Sync composed components:** complete for scalar and `take Handler` properties
  (self-write, child state across parent renders, clean-subtree zero-render, and
  borrowed-scalar freshness are tested). Not complete for the other shapes, which
  need the answers to Q1–Q3.
- **9B.5b:** remains the next step. It is not started. The three sync questions do
  not block 9B.5b's async work, but 9B.6b's composed async tests need Q1 and Q2.
- **Before 9B.6b:** answer Q1–Q3 (or accept the stated BLOCKED status), and keep
  the composed test set in `sync_reactive_e2e.rs` as the regression baseline.
- **Baseline for the next step:** non-doc **776 / 0 / 1 ignored, 71 binaries**
  (`/tmp/s/fix_final.log`). Doctests still fail for lack of rustdoc.
- **Docs updated:** `docs/release/KNOWN_LIMITATIONS.md` (9B.6a-fix section: fixed
  items and the four open items), `docs/runtime/RUNTIME_API.md` (composed
  registration protocol and env accessor).
