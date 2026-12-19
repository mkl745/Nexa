# Phase 09 9B.6a-pin Report — Node pins for composed `take` and `children` (Q2)

**Status: §6.1 IMPLEMENTED.** Q2 is closed for the composed shapes the generated
code registers: a `take` `Vec<ui::Node>` and `children`. A child-only render of
such a component keeps its children and no longer reports the §5.3 runaway. The
parent re-delivery soundness gap is closed. The node-pin rule has tests under
ASan and LSan.

**9B.6a is complete for the sync composed shapes that §6.1 covers.** It is **not**
complete for every `take` type. A `take` type that holds a node handle in another
form (a struct with a `Vec<ui::Node>` field, or an `Option<ui::Node>`) is not
registered, so it keeps the direct call. That gap is documented in §6 below and
in KNOWN_LIMITATIONS, and it needs a decision before 9B.6b (see §7).

Date: 2026-12-19. Branch `arena/ff995e4a-nexa`. Base `c14bc1d` (9B.6a-spec).

## 1. Pre-conditions and environment

- **Repository state.** Clean at start. HEAD equal to origin (`c14bc1d`).
- **Toolchain.** rustc and cargo 1.97.0 from `/tmp/arena-rust-installed/prefix/prefix/bin`
  (provisioned in the spec session; not persisted, so re-provisioned as needed).
  `rustdoc` is absent, so doctests cannot run.
- **Pre-condition: non-doc aggregate 782 / 0 / 0 across 71 binaries.** Measured in
  `/tmp/s/pin_baseline.log` before any edit. Met.

## 2. Decisions

- **Q2 pin design, as specified in the SPEC report §6.1.** Implemented as written:
  a per-node pin count; `nx_ui_node_pin` and `nx_ui_node_unpin`; the detached-node
  sweep skips pinned nodes; a zero-count unpin that is not in the committed tree
  frees the node; unpins issued during a render are deferred until after the
  parent's commit; and the thunk passes a copy of the handle list to each render.
- **Open question 1 (uncomposed `Vec<ui::Node>`). Settled, no change needed.**
  `composed_shape` accepts `Vec<ui::Node>` through `PropPass::NodeVec`, so every
  direct call to a component with such a prop is registered. A child-only render
  needs a registered env. A component that is not called directly has no env and
  no child-only render, so Q2 does not apply to it. I did not test whether a
  component can be called through a function value. If it can, that call creates
  no env, which is the same case.
- **Open question 2 (shutdown). Settled, no change needed to the spec.**
  `nx_ui_tree_shutdown` drains the deferred queue, then unregisters every component
  in the committed tree or with a live scope. Each env drop releases its pins
  before the node records are freed. A pinned node outside the tree is freed when
  its last pin is released. Test S5 covers this directly.

## 3. Spec updates

No new normative rule was added. The Q2 rule of STATE_MODEL §5.4 item 3 and
UI_LANGUAGE §4.3 is unchanged. Their "BLOCKED" wording was updated to "implemented".
The same change was made in ADR-0021 and KNOWN_LIMITATIONS. RUNTIME_API gained the
new public functions. The §5.4 item 3 wording now says which shapes are registered
and which are not.

## 4. Code changes

- `runtime/nexa-ui/nxr_ui.c` and `nxr_ui.h`:
  - Node record gains a `pins` count. The node table gains a deferred-unpin queue.
  - `nxui_node_free_single` detaches pinned children instead of freeing them.
  - `nxui_node_retained` treats a node as retained if it or an ancestor is pinned.
    The detached-node sweep skips retained nodes.
  - `nxui_free_unretained_subtree` frees an unretained subtree. A pinned child
    survives as a detached root.
  - `nx_ui_node_pin`, `nx_ui_node_unpin`, `*_many`, `nx_ui_node_pin_count`, and
    `nx_ui_node_deferred_unpin_count` are added.
  - `nx_ui_schedule_execute` drains the deferred queue on early return and after
    phase 1. `nx_ui_tree_shutdown` drains it first.
  - **Parent re-delivery defect (found and fixed in this step).**
    `nxui_walk_subtree` gains `nxui_walk_owner_is_member`. Before the fix, a
    walk of a child's subtree could bind the parent's context to the child's node.
    That made `nx_ui_node_for_component(parent)` return the child's `Text`, so the
    next replace grafted the new host root under the toggle column. A foreign
    owner, bound to another live node, is now not bound and not added to the
    component list. Walk entry, unbound, and self-bound owners still bind.
- `compiler/nexa-codegen-c/src/emit.rs`:
  - `PropPass` gains `NodeVec(MirTyId)` and `Owned(MirTyId)`.
  - `is_ui_node_ty`, `owned_prop_supported`, and `contains_ui_handle` are new.
    `composed_shape` uses them.
  - The composed call site pins each `NodeVec` handle with `nx_ui_node_pin_many`
    before `nx_ui_component_register`. Registration replaces the previous env, so
    the new pins are taken first and the old unpins are deferred.
  - The thunk copies the handle list for each render, and the env drop unpins.
  - `emit_composed_glue` moved after the drop and clone forward declarations.
- Frozen stages (parser, sema, HIR) are unchanged. MIR is unchanged.

## 5. Tests

**Runtime C ABI (`runtime/nexa-ui/tests/pin_abi_smoke.rs`, new binary).** Compiles
`nxr_core.c` + `nxr_ui.c` + `test_nxr_ui_pin.c` as one translation unit under
`-std=c11 -Wall -Wextra -Werror`, with ASan and LSan. It passes. Scenarios:

| Scenario | Rule checked |
|---|---|
| S1 | A pinned node detached by a schedule replace is not swept. |
| S2 | An unpin during a render is deferred until the parent's commit, then the node is freed. |
| S3 | A pinned child of a freed parent survives as a detached root and is freed at its own unpin. |
| S4 | Unregistering a component releases its env pin, and the node is collected. |
| S5 | Shutdown releases pins held by live components, frees a pinned orphan, and frees the tree. |

**Mutation check.** Disabling `nxui_node_retained` in a temp copy makes S1 fail at
`assert(nx_ui_node_is_alive(kid))`. The check is sensitive to the sweep skip.

**Codegen e2e (`compiler/nexa-codegen-c/tests/sync_reactive_e2e.rs`): 20 / 0 / 0.**
Previously 16 active tests. The pending Q2 test was renamed and flipped to assert
success: `composed_take_children_child_only_render_keeps_children`. Four tests are new:

| Test | Result |
|---|---|
| `composed_take_children_child_only_render_keeps_children` (was pending) | pass |
| `composed_take_children_parent_redelivery_replaces_retained_children` | pass (this was a real defect before the walk-owner fix) |
| `composed_take_children_detached_then_reattached_is_not_swept` | pass |
| `composed_take_children_unmount_releases_pinned_nodes` | pass, LSan clean |
| `composed_take_string_child_only_and_redelivery_keep_value` | pass, ASan and LSan clean |

The string test's `title == "hello"` comparison was rejected by sema (E0201), and a
`String::from("hello")` comparison leaked the temporary. The test now uses
`title.is_empty()`, which takes the `String` by reference. The body reads the
value without moving it. Moving a `String` into a builtin `str` prop or into `==`
leaks at root level too (see §6).

The V-01, V-12, and V-13 active tests are unchanged. The diff removes only the
pending test's lines.

**Workspace.** `cargo test --workspace --offline --no-fail-fast`
(`/tmp/s/pin_final.log`): **787 passed, 0 failed, 0 ignored, 72 binaries**, plus 28
doc targets that cannot run here (rustdoc missing). Exit 101 is the same as the
baseline, and all 28 failures are "could not execute process `rustdoc`". The
baseline was 782 / 0 / 0 across 71 binaries (`/tmp/s/pin_baseline.log`). The change
is +4 e2e tests and +1 ABI binary with one test. The doc edits were made after this
run. No test reads the docs.

**Other checks.**
- `nexa-ui` package tests: all pass (53 unit tests, plus the ABI smoke targets, including `pin_abi_smoke`). The doctest target is the rustdoc limit above.
- `rustfmt --check`: the new ABI file is clean. `emit.rs` and the e2e file already
  fail `rustfmt --check` at HEAD, so I did not reformat them.

## 6. Remaining gaps

1. **Node-holding `take` shapes keep the direct call (documented, not fixed).** A
   `take` type that holds a node handle other than a direct `Vec<ui::Node>`, such as
   a struct with a `Vec<ui::Node>` field, is not registered. A probe
   (`take h: Holder` with `kids: Vec<ui::Node>`, child state written by a button)
   compiled and ran with no runaway, no leak, and no use-after-free under ASan and
   LSan. But the child's own write re-rendered the parent chain, so §5.1 is not met
   for that shape. Extending pins to these types needs a generated walk of their
   node fields. That is a new mechanism, not part of §6.1. The probe was removed.
2. **Moving a `String` into a builtin `str` prop leaks (pre-existing).** The moved
   `String` is not freed at root level either. The owner is a later phase (9C/9D).
   Not a 9B.6a change.
3. **E0412 is enforced in the generated-C backend.** The sema element-site check is
   a follow-up. Sema is frozen for this step.
4. **Literal recognition is a MIR-level analysis.** It is limited to single-assignment
   copies with a 16-hop cap. Completeness beyond that is unverified.
5. **OQ-UI-20 and OQ-UI-21 remain OPEN.** Hook follow-up renders apply at the next
   input tick (OQ-UI-21). Their resolution is out of scope.
6. **Doctests cannot run** (rustdoc is not provisioned). This is the baseline's
   28-target exit 101.

## 7. Handoff

- **Is Q2 implemented?** Yes, for the composed `take Vec<ui::Node>` and `children`
  shapes. The spec §6.1 design is implemented as written, and the two open
  questions are settled without a spec change (see §2).
- **Is 9B.6a complete for sync composed shapes?** Complete for the composed shapes
  §6.1 covers, with the tests in §5. **Not** complete for a `take` type that holds
  a node handle in another form (gap 1). That shape keeps the direct call, so a
  child-only write re-renders through the parent. This is a decision for you, not
  a blocker I found.
- **Decision needed from you before 9B.6b:** should gap 1 be closed (generated pin
  walk for node-holding structs and `Option`s), or carried as a known limitation?
  I have not changed anything for it.
- **Is 9B.5b next?** Yes, per the plan. I have not started 9B.5b, and I have not
  started 9B.6b.
- **Baseline for the next step:** non-doc **787 / 0 / 0 across 72 binaries**
  (`/tmp/s/pin_final.log`). Doctests remain rustdoc-limited.
