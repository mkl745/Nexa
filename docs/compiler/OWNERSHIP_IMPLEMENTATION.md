# Ownership Implementation (Phase 04, MVP)

MVP ownership/resource checking per `docs/specification/MEMORY_MODEL.md`
and ADR-0004 (move-by-default, `borrow`/`mut`/`take` parameters, views,
return-borrow elision). This describes what the checker **actually
implements**; it makes no claim of Rust-equivalent guarantees. Features
listed under "Not implemented" are out of MVP scope.

## Model

* **Moves are default** for non-`Copy` values at `take` parameters, take
  receivers, and moves into owned storage. `Copy` types (primitives,
  references, function pointers, tuples/arrays of `Copy`, structs/enums
  with `derive_copy`) are copied instead.
* Every function gets an `FnAnalysis` record: `moves`, `borrows`,
  `accesses`, `awaits`, `local_types`, `mutable` bindings, return-origin
  state, and view origins.

## Flow-sensitive move state

* `moved: Vec<Place>` where `Place = { root: SymbolId, fields: [...] }`
  (`[]` index projections, `*` derefs).
* `record_move` marks a place moved; `clear_moved` re-initializes it on
  assignment; `moved_blocker` finds a prefix that blocks a use.
* **Branches** — each arm starts from the pre-branch state; the join is
  the *union* of moved sets (a value moved on either path is moved after).
* **Loops** — the body starts from the loop-head state; the exit state is
  `pre ∪ body-end`; a second-iteration pass reports uses in the body that
  rely on values moved earlier in the same body (`E0401` at the loop
  close, filtered to body-statement accesses).
* **Function boundaries** — parameters start owned (mode applied);
  moves are per-function; no cross-function flow analysis.

## Borrow tracking

* `BorrowRecord { place, mutable, holder, stmt, span }` — created by:
  * auto-borrow at argument/return positions (temporary, holder `None`);
  * receiver coercion for `borrow`/`mut` methods;
  * **view bindings** — `let view: borrow T = place;` records a
    holder-bound borrow rooted at the origin place (the binding keeps the
    borrow live until its last use).
* Borrow *creation* is also recorded as an access (`BorrowShared`/
  `BorrowMut`) so exclusive borrows taken while a shared view is live
  conflict.
* **E0402 (conflicting borrows)** — post-pass over accesses × borrows:
  the borrow must precede the access, places must overlap, and the borrow
  must be live at the access (holder-bound: holder's last use ≥ access
  statement; temporary: same statement only). Writes/moves conflict with
  any live overlapping borrow; reads conflict with live *mutable*
  borrows; same-place reborrow through the same holder is exempt.
* **NLL-style last-use pass** — liveness uses `last_use(holder)` from the
  access log; holder-less borrows live only within their statement.

## Mutation rules (E0403)

A write is allowed when the place root is a `mut` binding, a parameter
declared `mut`/`take`, or the root's type deep-resolves to
`Reference(Mut, _)` (mutation through an exclusive reference, including
the deref target of `*r`). Otherwise `E0403`. Writing through a temporary
deref (`*lock_guard.get_mut() = ...`) has no binding root and is allowed
(the exclusive reference is the capability).

## Return-borrow elision (E0410 / E0411 / E0412)

* A return expression rooted at a **local** reports `E0410` (view would
  outlive its owner).
* Returns rooted at parameters are recorded; two *different* parameter
  roots in one function report `E0411` (ambiguous source).
* Storing a view into a non-local place (field/index projection or a
  parameter-rooted place) reports `E0412`.

## Cleanup (defer)

`defer` statements are validated for expression well-typedness; execution
order (LIFO before scope drop) is a backend concern (Phase 06+). The
checker does not yet model drop order for ownership purposes.

## Async interactions (E0420)

Borrows held by bindings across an `.await` point are reported `E0420`
(the MVP rule from ADR-0004: no raw local borrows across awaits; reborrow
after the await or move an owned value into the future). `E0421` (pinned
futures) is **not implemented** in MVP.

## Disjoint mutable projection

`split_at_mut(values, at) -> (mut [T], mut [T])` is a builtin signature;
the two returned views are distinct places, so writing through both is
accepted. The parent-freezing behavior described in EXP_2B is a runtime
/backend contract, not yet enforced statically.

## `is_copy`

Primitives, references, function pointers, tuples/arrays of copy elements,
and nominal types with `derive_copy`. `String` and heap containers are
not `Copy`. Generic parameters count as `Copy` only through an explicit
`Copy` bound on the current signature (checked at deref-copy coercion
sites).

## Not implemented (out of MVP)

* `E0405` overlapping-projection conflicts (iterator invalidation),
  `E0407` strong-cycle lint `W0420`, full `E0412` view-escape matrix,
  `E0421` pinning, cross-function borrow summaries, drop-order
  (NLL/region) inference, and any claim of Rust-equivalent soundness.

## Tests

`compiler/nexa-sema/tests/semantic.rs` — use-after-move (`E0401`),
conflicting borrows (`E0402`), immutable mutation (`E0403`),
return-of-local (`E0410`), move-then-reuse acceptance, and the
`split_at_mut` disjoint-views case; `ownership::tests::places_overlap_prefixes`
unit-tests place overlap; fixture regressions (`ownership.nx`,
`valid_core.nx`) pin end-to-end behavior.
