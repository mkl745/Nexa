# ADR-0021: Composed Props, Child-Owned Storage, and the Empty Pager

- **Status:** Accepted for Q1 and Q3 (implemented in 9B.6a-spec); Accepted for
  Q2 and implemented in 9B.6a-pin (node pins; see Consequences)
- **Date:** 2026-12-19
- **Related:** UI_LANGUAGE §4.2, §4.3, §8.2, §8.3, §8.5, §9.6, §10 (V-13);
  STATE_MODEL §4.2, §5.1–5.4, §11, §14.1; ADR-0005 (panic/abort); ADR-0020
  (erased handler table)
- **Resolves:** the three composed-prop questions Q1–Q3 in
  `reports/PHASE_09_9B6A_FIX_REPORT.md` §5
- **Does not resolve:** OQ-UI-20, OQ-UI-21 (both stay OPEN)
- **Evidence:** `reports/PHASE_09_9B6A_SPEC_REPORT.md`,
  `compiler/nexa-codegen-c/tests/sync_reactive_e2e.rs`

## Context

9B.6a-fix made composed children registered and re-renderable on their own
writes. Three questions stayed open because a child can outlive the frame that
built its props.

- **Q1.** A `borrow` property of a child can refer to a value owned by the
  caller's render frame. A child re-render or hook can read it after that frame
  returns. A non-Copy borrow (such as `borrow str`) therefore cannot be stored
  by pointer.
- **Q2.** A `take` property, or the `children` vector, is consumed by the
  render. A child-only render needs it again, and the spec gave no re-delivery
  rule.
- **Q3.** The verbatim V-13 `Pager` guard `page.get() >= page_count` does not
  terminate at `page_count == 0`. A write of `0` marks the Pager dirty at every
  render. §8.5 requires a terminating hook, so the sample is wrong, not the
  runtime.

## Decision

**Q1 — borrow across element sites.** A `borrow` property of a user component
passed at an element site must receive a value the child can keep: a scalar or
`Copy` value, stored by value in the child instance, or a `str` whose value is a
string literal (static bytes), stored as its `nx_str` value. Any other borrow
argument is rejected with **E0412** at the element call. A forwarded non-Copy
borrow is rejected; the outer component takes the value instead. The literal
test follows single-assignment copies, so `let t = "x"` counts as a literal.
Root components are host-entered and are not affected.

**Q2 — take and children across child-only renders.** A non-Copy `take`
property or `children` value is moved into runtime-owned storage of the child
instance at parent delivery. It is retained across child-only renders and
replaced by the next parent delivery. It is dropped at unmount after the task
scope drains. Node handles held there are pinned until released.

**Q3 — empty collection and the pager.** The corrected guard is
`if page_count > 0 && page.get() >= page_count { page.set(0) }`, in both the
Compact and Pro forms. With `page_count == 0` the view renders `No pages` and the
hook performs no write. The page value is kept and clamped at the first
non-empty update. The rule is generalized in UI_LANGUAGE §8.5: a clamp over a
collection must include the non-empty condition.

## Alternatives considered

- **Q1 — keep the borrow pointer valid by extending the parent frame.** Rejected.
  Hook and child-only reads happen after the frame, so no finite extension is
  sound.
- **Q1 — clone a non-Copy borrow into the child.** Rejected. §4.2 forbids
  implicit cloning.
- **Q1 — reject all borrows except scalars.** Rejected for literals. A literal is
  the common case and is safe, so it stays allowed.
- **Q2 — clone `take` values at delivery.** Rejected. `Vec<ui::Node>` holds
  node handles, which are not clonable values. A clone would duplicate node
  ownership.
- **Q2 — forbid child-only renders of such components.** Rejected. §5.1 requires
  a child's own write to render that child.
- **Q3 — reset the page to 0 at count 0 (the test-only guard `page > 0 && …`).**
  Rejected as the spec rule. It writes at an empty collection, which the chosen
  rule avoids. The test-only form is retired.
- **Q3 — make writes of equal values no-ops.** Rejected: §3.2 and §11.1 require
  an equal `set` to mark dirty.

## Consequences

- Forwarding a `borrow` property of a non-Copy type to a child is no longer
  allowed. Such code must pass a `take` value. The Pro and Compact V-01 and
  V-12 root samples are unchanged. They are host-entered, not composed.
- The E0412 check runs in the generated-C backend, not in sema. The proper home
  is a sema element-site check. Sema is frozen for this step, so that move is a
  follow-up.
- **Q2 is implemented in 9B.6a-pin.** A node handle held by a composed `take`
  `Vec<ui::Node>` or `children` is pinned by the child env. The detached-node
  sweep skips pinned nodes. An unpin from a parent re-delivery is deferred until
  after that parent's commit. Unmount releases the pins. A `take` type that
  holds a node handle in another form is not registered and keeps the direct
  call. It is a known limitation, not part of this decision.
- A string literal written inline, or bound to a `let`, is a literal. A `str`
  that is a parameter, a call result, or a local with several definitions is not.

## Revisit criteria

- Revisit Q1 when sema can prove a `str` view is static, or when a lifetime
  annotation for `borrow` across components is specified.
- Q2 revisit criterion met in 9B.6a-pin: node pinning is implemented and the
  child-only tests for `children` and `take` pass (see
  `composed_take_children_child_only_render_keeps_children` and the other
  `composed_take_children_*` tests).
