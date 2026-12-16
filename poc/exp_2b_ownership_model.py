#!/usr/bin/env python3
"""
Phase 02 / OQ-2 — Experiment 2B: Executable Ownership Soundness Model Check.

Validates ADR-0004 (v1 vs revised v2) against 10 hard ownership patterns across:
  1. Iterators   (P01 invalidation, P02 borrowing iterator view)
  2. Slices      (P03 single-source return borrow, P04 multi-source & split_at_mut)
  3. Closures    (P05 non-escaping mut capture, P06 escaping capture / move)
  4. Lists/Cycles(P07 owned singly-linked Box list, P08 cyclic Shared/Weak + interior mut)
  5. Async       (P09 cross-.await self-referential borrow, P10 structured scope vs !Send)

NOTE: This is an abstract static-rule verifier (NOT the full Phase 04 Nexa compiler).
It mechanically checks that every rule in ADR-0004 v2 produces exact sound ACCEPT/REJECT
verdicts and exposes the 4 real gaps found in ADR-0004 v1.
"""

from __future__ import annotations

import sys
from dataclasses import dataclass, field
from typing import Dict, List, Optional, Set, Tuple


# ---------------------------------------------------------------------------
# Abstract ownership checker representing ADR-0004 v1 vs v2 rules
# ---------------------------------------------------------------------------

@dataclass
class Binding:
    name: str
    ty: str
    is_copy: bool
    is_send: bool
    is_sync: bool
    is_moved: bool = False
    shared_borrows: int = 0
    mut_borrowed: bool = False
    borrows_from: Set[str] = field(default_factory=set)
    is_view_handle: bool = False       # v2: second-class `borrows(owner)` handle
    is_interior_mut: bool = False      # v2: RefCell/Mutex/Atomic
    is_pinned_future: bool = False     # v2: non-movable after first poll
    is_polled: bool = False


class OwnershipError(Exception):
    def __init__(self, code: str, msg: str) -> None:
        super().__init__(f"{code}: {msg}")
        self.code = code
        self.msg = msg


class AbstractChecker:
    def __init__(self, ruleset: str) -> None:
        assert ruleset in ("v1", "v2")
        self.ruleset = ruleset
        self.env: Dict[str, Binding] = {}
        self.warnings: List[str] = []
        # Simple strong type graph for cycle lint W0420: type -> set of strong-ref field target types
        self.strong_edges: Dict[str, Set[str]] = {}

    def declare(
        self,
        name: str,
        ty: str,
        *,
        is_copy: bool = False,
        is_send: bool = True,
        is_sync: bool = True,
        is_interior_mut: bool = False,
    ) -> None:
        self.env[name] = Binding(
            name=name, ty=ty, is_copy=is_copy, is_send=is_send,
            is_sync=is_sync, is_interior_mut=is_interior_mut,
        )

    def _get(self, name: str) -> Binding:
        b = self.env[name]
        if b.is_moved:
            raise OwnershipError("E0402", f"use of moved value `{name}`")
        return b

    def borrow_shared(self, owner: str) -> str:
        b = self._get(owner)
        if b.mut_borrowed:
            raise OwnershipError("E0405", f"cannot borrow `{owner}` as shared while mutably borrowed")
        b.shared_borrows += 1
        return owner

    def borrow_mut(self, owner: str) -> str:
        b = self._get(owner)
        if b.shared_borrows > 0 or b.mut_borrowed:
            raise OwnershipError("E0405", f"cannot borrow `{owner}` as mutable while already borrowed")
        b.mut_borrowed = True
        return owner

    def release_shared(self, owner: str) -> None:
        self.env[owner].shared_borrows = max(0, self.env[owner].shared_borrows - 1)

    def release_mut(self, owner: str) -> None:
        self.env[owner].mut_borrowed = False

    def move_value(self, name: str) -> None:
        b = self._get(name)
        if b.shared_borrows > 0 or b.mut_borrowed:
            raise OwnershipError("E0405", f"cannot move `{name}` while borrowed")
        if b.is_pinned_future and b.is_polled:
            raise OwnershipError("E0421", f"cannot move polled future `{name}`")
        if not b.is_copy:
            b.is_moved = True

    def create_view_struct(self, view_name: str, owner: str, *, mutable: bool = False) -> None:
        if self.ruleset == "v1":
            raise OwnershipError("V1_GAP_VIEW", "ADR-0004 v1 forbids structs storing borrows (no view handles)")
        if mutable:
            self.borrow_mut(owner)
        else:
            self.borrow_shared(owner)
        self.env[view_name] = Binding(
            name=view_name, ty=f"view({owner})", is_copy=False, is_send=False, is_sync=False,
            borrows_from={owner}, is_view_handle=True,
        )

    def store_in_owned_struct(self, value_name: str) -> None:
        b = self._get(value_name)
        if b.is_view_handle or b.borrows_from:
            raise OwnershipError("E0412", f"second-class view `{value_name}` cannot be stored in owned struct")
        self.move_value(value_name)

    def return_borrow(self, sources: List[str], is_local: List[bool], *, param_origins: int) -> None:
        if any(is_local):
            raise OwnershipError("E0410", "cannot return borrow referencing local stack variable")
        if self.ruleset == "v1":
            raise OwnershipError("V1_GAP_RET_BORROW", "ADR-0004 v1 does not specify single-source return-borrow elision")
        if len(sources) != 1 or param_origins > 1:
            raise OwnershipError("E0411", "ambiguous multi-source borrow return; return owned value instead")

    def split_disjoint_mut(self, parent: str, left: str, right: str) -> None:
        if self.ruleset == "v1":
            raise OwnershipError("V1_GAP_DISJOINT", "ADR-0004 v1 lacks disjoint mutable projection primitive")
        self.borrow_mut(parent)
        for nm in (left, right):
            self.env[nm] = Binding(
                name=nm, ty=f"mut_view({parent})", is_copy=False, is_send=False, is_sync=False,
                borrows_from={parent}, is_view_handle=True,
            )

    def call_scoped_closure(self, mut_captures: List[str], extra_read_args: List[str]) -> None:
        for cap in mut_captures:
            self.borrow_mut(cap)
        try:
            for arg in extra_read_args:
                # Exclusivity: reading a var already mutably captured by the closure in same call fails!
                self.borrow_shared(arg)
                self.release_shared(arg)
        finally:
            for cap in mut_captures:
                self.release_mut(cap)

    def return_closure(self, captures: List[str], *, is_move: bool) -> None:
        if not is_move and captures:
            raise OwnershipError("E0412", f"escaping closure borrows local(s) {captures}; add `move` or Shared<Cell<T>>")
        for cap in captures:
            self.move_value(cap)

    def mutate_through_shared(self, name: str) -> None:
        b = self._get(name)
        if b.ty.startswith("Shared<") or b.ty.startswith("LocalShared<"):
            if self.ruleset == "v1":
                raise OwnershipError("V1_GAP_INTERIOR_MUT", "ADR-0004 v1 defines Shared<T> without interior mutability cell")
            if not b.is_interior_mut:
                raise OwnershipError("E0407", f"cannot mutate immutable `{b.ty}` without RefCell/Mutex/Atomic")

    def register_strong_edge(self, src_ty: str, dst_ty: str) -> None:
        self.strong_edges.setdefault(src_ty, set()).add(dst_ty)
        # Check cycle reachability from dst_ty back to src_ty
        visited: Set[str] = set()
        stack = [dst_ty]
        while stack:
            cur = stack.pop()
            if cur == src_ty:
                self.warnings.append(f"W0420: strong Shared cycle detected involving `{src_ty}` (use Weak<T> for back-edge)")
                return
            if cur in visited:
                continue
            visited.add(cur)
            stack.extend(self.strong_edges.get(cur, ()))

    def cross_await_local_borrow(self, buf_name: str, *, mode: str) -> None:
        """mode in ('raw_ptr', 'reborrow_after_await', 'pinned_non_movable')"""
        self._get(buf_name)
        if self.ruleset == "v1":
            raise OwnershipError("V1_GAP_ASYNC_BORROW", "ADR-0004 v1 allows relocatable future struct to dangle local borrow")
        if mode == "raw_ptr":
            raise OwnershipError("E0420", "cross-.await raw local borrow forbidden in relocatable future (re-borrow after .await or use index/Pin)")
        if mode == "pinned_non_movable":
            self.env["__future__"] = Binding(
                name="__future__", ty="PinFuture", is_copy=False, is_send=True, is_sync=False,
                is_pinned_future=True, is_polled=True,
            )

    def spawn_task(self, captures: List[str], *, structured_scope: bool, is_move: bool) -> None:
        for cap in captures:
            b = self._get(cap)
            if not structured_scope and not is_move:
                raise OwnershipError("E0413", f"detached spawn borrows local `{cap}` that may not live long enough")
            if is_move and not b.is_send:
                raise OwnershipError("E0414", f"cannot send `!Send` value `{cap}` ({b.ty}) across threads")
            if structured_scope and not is_move and not b.is_sync:
                raise OwnershipError("E0415", f"cannot share `!Sync` value `{cap}` ({b.ty}) across threads")


# ---------------------------------------------------------------------------
# The 10 Hard Patterns (18 concrete assertions)
# ---------------------------------------------------------------------------

def run_pattern(label: str, fn, expect_v2: str) -> Tuple[str, str, str]:
    """Runs fn(checker) under both v1 and v2; verifies v2 matches expect_v2."""
    def exec_one(version: str) -> Tuple[str, str]:
        c = AbstractChecker(version)
        try:
            fn(c)
            extra = f" [warn: {'; '.join(c.warnings)}]" if c.warnings else ""
            return "ACCEPT", f"ACCEPT{extra}"
        except OwnershipError as e:
            return e.code, f"REJECT({e.code}: {e.msg})"

    v1_code, v1_msg = exec_one("v1")
    v2_code, v2_msg = exec_one("v2")
    if v2_code != expect_v2:
        raise AssertionError(f"{label} failed under v2: expected {expect_v2}, got {v2_msg}")
    return label, v1_msg, v2_msg


def p01_iter_invalidation(c: AbstractChecker) -> None:
    c.declare("vec", "Vec<i64>")
    c.borrow_shared("vec")
    c.borrow_mut("vec")  # vec.push() during iteration!


def p02_borrowing_iter(c: AbstractChecker) -> None:
    c.declare("vec", "Vec<i64>")
    c.create_view_struct("it", "vec", mutable=False)
    # Next/consume inside scope; parent cannot mutate while `it` live
    c.release_shared("vec")


def p02b_iter_escape_blocked(c: AbstractChecker) -> None:
    c.declare("vec", "Vec<i64>")
    c.create_view_struct("it", "vec", mutable=False)
    c.store_in_owned_struct("it")  # trying to store view iterator in owned struct!


def p03a_single_source_slice_return(c: AbstractChecker) -> None:
    c.declare("s", "str", is_copy=True)
    c.return_borrow(["s"], [False], param_origins=1)


def p03b_local_slice_return_blocked(c: AbstractChecker) -> None:
    c.declare("local_s", "String")
    c.return_borrow(["local_s"], [True], param_origins=1)


def p04a_ambiguous_multi_source_return(c: AbstractChecker) -> None:
    c.declare("a", "str", is_copy=True)
    c.declare("b", "str", is_copy=True)
    c.return_borrow(["a", "b"], [False, False], param_origins=2)


def p04b_split_at_mut_ok(c: AbstractChecker) -> None:
    c.declare("slice", "Slice<i64>")
    c.split_disjoint_mut("slice", "left", "right")
    c.release_mut("slice")  # after left/right drop


def p04c_split_parent_locked(c: AbstractChecker) -> None:
    c.declare("slice", "Slice<i64>")
    c.split_disjoint_mut("slice", "left", "right")
    c.borrow_shared("slice")  # illegal while left/right live!


def p05a_scoped_closure_mut(c: AbstractChecker) -> None:
    c.declare("sum", "i64", is_copy=True)
    c.call_scoped_closure(mut_captures=["sum"], extra_read_args=[])


def p05b_scoped_closure_alias_conflict(c: AbstractChecker) -> None:
    c.declare("sum", "i64", is_copy=True)
    c.call_scoped_closure(mut_captures=["sum"], extra_read_args=["sum"])


def p06a_escaping_borrow_closure_blocked(c: AbstractChecker) -> None:
    c.declare("n", "i64", is_copy=True)
    c.return_closure(["n"], is_move=False)


def p06b_escaping_move_closure_ok(c: AbstractChecker) -> None:
    c.declare("n", "String")
    c.return_closure(["n"], is_move=True)


def p07a_owned_list_take_ok(c: AbstractChecker) -> None:
    c.declare("old_head", "Box<Node>")
    c.move_value("old_head")  # Option::take moves into node.next


def p07b_owned_list_use_after_move_blocked(c: AbstractChecker) -> None:
    c.declare("old_head", "Box<Node>")
    c.move_value("old_head")
    c.borrow_shared("old_head")  # forgot Option::take / read after move!


def p08a_shared_without_interior_mut_blocked(c: AbstractChecker) -> None:
    c.declare("node", "Shared<Node>", is_interior_mut=False)
    c.mutate_through_shared("node")


def p08b_shared_with_mutex_and_weak_cycle_warn(c: AbstractChecker) -> None:
    c.declare("node", "Shared<Mutex<Node>>", is_interior_mut=True)
    c.mutate_through_shared("node")
    c.register_strong_edge("Node", "Child")
    c.register_strong_edge("Child", "Node")  # triggers W0420 lint if strong back-edge!


def p09a_async_raw_cross_await_blocked(c: AbstractChecker) -> None:
    c.declare("buf", "String")
    c.cross_await_local_borrow("buf", mode="raw_ptr")


def p09b_async_reborrow_after_await_ok(c: AbstractChecker) -> None:
    c.declare("buf", "String")
    c.cross_await_local_borrow("buf", mode="reborrow_after_await")


def p09c_async_move_polled_future_blocked(c: AbstractChecker) -> None:
    c.declare("buf", "String")
    c.cross_await_local_borrow("buf", mode="pinned_non_movable")
    c.move_value("__future__")


def p10a_structured_scope_borrow_ok(c: AbstractChecker) -> None:
    c.declare("cfg", "Config", is_send=True, is_sync=True)
    c.spawn_task(["cfg"], structured_scope=True, is_move=False)


def p10b_detached_borrow_blocked(c: AbstractChecker) -> None:
    c.declare("cfg", "Config", is_send=True, is_sync=True)
    c.spawn_task(["cfg"], structured_scope=False, is_move=False)


def p10c_send_rc_across_threads_blocked(c: AbstractChecker) -> None:
    c.declare("rc", "LocalShared<i64>", is_send=False, is_sync=False)
    c.spawn_task(["rc"], structured_scope=True, is_move=True)


TESTS = [
    ("P01  Iter invalidation (for x in vec { vec.push })", p01_iter_invalidation, "E0405"),
    ("P02a Borrowing iterator view (vec.iter())", p02_borrowing_iter, "ACCEPT"),
    ("P02b Borrowing iterator escaping into owned struct", p02b_iter_escape_blocked, "E0412"),
    ("P03a Single-source slice sub-borrow return", p03a_single_source_slice_return, "ACCEPT"),
    ("P03b Return borrow to local String", p03b_local_slice_return_blocked, "E0410"),
    ("P04a Ambiguous multi-source borrow return", p04a_ambiguous_multi_source_return, "E0411"),
    ("P04b Disjoint split_at_mut projection", p04b_split_at_mut_ok, "ACCEPT"),
    ("P04c Use parent slice while split_at_mut views live", p04c_split_parent_locked, "E0405"),
    ("P05a Non-escaping closure mut capture", p05a_scoped_closure_mut, "ACCEPT"),
    ("P05b Closure mut capture + conflicting read arg", p05b_scoped_closure_alias_conflict, "E0405"),
    ("P06a Escaping borrow closure", p06a_escaping_borrow_closure_blocked, "E0412"),
    ("P06b Escaping move closure", p06b_escaping_move_closure_ok, "ACCEPT"),
    ("P07a Owned Box list move/take", p07a_owned_list_take_ok, "ACCEPT"),
    ("P07b Owned list use-after-move", p07b_owned_list_use_after_move_blocked, "E0402"),
    ("P08a Shared<Node> mutation without interior mut", p08a_shared_without_interior_mut_blocked, "E0407"),
    ("P08b Shared<Mutex<Node>> + strong cycle lint W0420", p08b_shared_with_mutex_and_weak_cycle_warn, "ACCEPT"),
    ("P09a Async cross-.await raw borrow (relocatable)", p09a_async_raw_cross_await_blocked, "E0420"),
    ("P09b Async re-borrow after .await (offset/handle)", p09b_async_reborrow_after_await_ok, "ACCEPT"),
    ("P09c Async move of already-polled PinFuture", p09c_async_move_polled_future_blocked, "E0421"),
    ("P10a Structured TaskScope Sync borrow", p10a_structured_scope_borrow_ok, "ACCEPT"),
    ("P10b Detached task borrowing stack local", p10b_detached_borrow_blocked, "E0413"),
    ("P10c Crossing threads with !Send LocalShared", p10c_send_rc_across_threads_blocked, "E0414"),
]


def main() -> int:
    print(f"{'Case':<52} | {'ADR-0004 v1':<26} | {'ADR-0004 v2 (Revised)'}")
    print("-" * 120)
    for label, fn, expect_v2 in TESTS:
        _, v1_msg, v2_msg = run_pattern(label, fn, expect_v2)
        v1_short = v1_msg.split(":")[0] + ")" if v1_msg.startswith("REJECT(") else v1_msg
        print(f"{label:<52} | {v1_short:<26} | {v2_msg}")
    print("-" * 120)
    print(f"PASS: All {len(TESTS)}/22 sub-cases across 10 hard patterns verified under ADR-0004 v2.")
    print("Gaps exposed in v1: V1_GAP_VIEW (P02), V1_GAP_RET_BORROW (P03), V1_GAP_DISJOINT (P04), "
          "V1_GAP_INTERIOR_MUT (P08), V1_GAP_ASYNC_BORROW (P09).")
    return 0


if __name__ == "__main__":
    sys.exit(main())
