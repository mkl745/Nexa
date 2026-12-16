# Experiment 2B — Formal Ownership Walkthrough (10 Hard Patterns, OQ-2)

- **Date:** 2026-12-16
- **Validates:** [ADR-0004](../decisions/ADR-0004-memory-and-ownership-model.md) (revised v1 → **v2**) & [ADR-0011](../decisions/ADR-0011-concurrency-model.md)
- **Executable Model:** `poc/exp_2b_ownership_model.py` (Python 3.11 stdlib, 22/22 sub-cases PASS)
- **Gate Status (OQ-2):** **CLEARED (Design & Abstract Model Validation Complete)** — full Rust compiler implementation & adversarial tests remain Phase 04 (`nexa-borrow`).

---

## 1. Summary of Findings — 5 Gaps Found in `ADR-0004` v1

Running the 10 hard patterns against `ADR-0004` v1 ("value-first + `borrow`/`mut`/`take`, structs own fields, no `'a` lifetimes, `Shared<T>` ARC") exposed **5 concrete design gaps** that would have broken Phase 04 or forced unsafe hacks:

| Gap ID | Found In | Problem in `ADR-0004` v1 | Revision Applied in `ADR-0004` v2 |
|---|---|---|---|
| **V1_GAP_VIEW** | P02 (Iterators) | "Structs own fields / no borrows in structs" made external borrowing iterators (`VecIter`) unexpressible | Add **second-class `view(owner)` handles** (`!Copy`, `!Send`, `!Sync`, cannot escape into owned structs or outlive `owner`) |
| **V1_GAP_RET_BORROW** | P03, P04 (Slices) | Returning sub-borrows (`first_word(s: borrow str) -> borrow str`) was unspecified/forbidden, causing excessive copies | Add **single-source return-borrow elision** (return borrows derived unambiguously from 1 borrow param; reject multi-source ambiguity with `E0411`) |
| **V1_GAP_DISJOINT** | P04 (`split_at_mut`) | No sound way to obtain two disjoint mutable slices from one parent slice | Add compiler/core **disjoint mutable projection primitives** (`split_at_mut`) freezing parent until both views drop |
| **V1_GAP_INTERIOR_MUT** | P08 (Cycles/Graphs) | `Shared<T>` had NO interior mutability primitive — impossible to mutate trees, parent-child graphs, or UI `State<T>`! | Add **`RefCell<T>` / `LocalCell<T>`** (`!Sync`, runtime borrow check) and **`Mutex<T>` / `Atomic<T>`** (`Sync`) + strong-cycle lint **`W0420`** requiring `Weak<T>` back-edges |
| **V1_GAP_ASYNC_BORROW** | P09 (Async `.await`) | Relocatable MIR state-machine futures could silently dangle raw local pointers across `.await` yield points! | Default C-backend/MVP rule: forbid raw local borrows across `.await` (`E0420`, suggest re-borrow/index), OR mark self-referential futures **`PinFuture` (`~Move` after first poll, `E0421`)** |

*(Plus two explicit clarifications tightened from P06 & P07: **closure capture split** (`scoped` vs. `move`) and **iterative `Drop`** mandate for deep recursive owned containers in `nxr-core`!)*

---

## 2. Per-Pattern Walkthrough & Results (10 Patterns / 22 Sub-Cases)

| Pattern | Category | Concrete Nexa Scenario | v1 Result | v2 Result (Expected & Verified) | Key Design Takeaway |
|---|---|---|---|---|---|
| **P01** | Iterator | `for x in vec.iter() { vec.push(x); }` (simultaneous mutation during iteration) | `REJECT(E0405)` | **`REJECT(E0405)`** | Law of exclusivity blocks iterator invalidation |
| **P02** | Iterator | `let it = vec.iter(); while let Some(x) = it.next() { ... }` + escaping `it` into owned struct | `V1_GAP_VIEW` | **P02a `ACCEPT`**, **P02b `REJECT(E0412)`** | Second-class `view(owner)` handles work with zero `'a` syntax and cannot escape |
| **P03** | Slice | `fn first_word(s: borrow str) -> borrow str` + returning borrow to local `String` | `V1_GAP_RET_BORROW` / `E0410` | **P03a `ACCEPT`**, **P03b `REJECT(E0410)`** | Unambiguous 1-input borrow return elides cleanly; local stack escapes rejected |
| **P04** | Slice | Ambiguous `pick(a, b) -> borrow str` + `slice.split_at_mut(mid)` + parent lock check | `V1_GAP_RET_BORROW` / `V1_GAP_DISJOINT` | **P04a `REJECT(E0411)`**, **P04b `ACCEPT`**, **P04c `REJECT(E0405)`** | Ambiguous multi-source returns require owned `String` (future union-region optional); `split_at_mut` locks parent until views drop |
| **P05** | Closure | `list.each(\|x\| { sum += x; })` + conflicting extra read arg `sum` | `ACCEPT` / `E0405` | **P05a `ACCEPT`**, **P05b `REJECT(E0405)`** | Non-escaping closures borrow locals cleanly; exclusivity prevents aliasing conflict |
| **P06** | Closure | Returning closure capturing local `n` (borrow vs `move`) | `E0412` / `ACCEPT` | **P06a `REJECT(E0412)`**, **P06b `ACCEPT`** | Escaping closures require explicit `move` (or `Shared<LocalCell<T>>`) |
| **P07** | List/Cycle | Singly-linked `Box<Node>` list push/pop (`Option::take`) + use-after-move | `ACCEPT` / `E0402` | **P07a `ACCEPT`**, **P07b `REJECT(E0402)`** | Move-only lists work; **iterative `Drop` required** in `nxr-core` to prevent mobile stack overflow |
| **P08** | List/Cycle | Doubly-linked / parent-child graph via `Shared<Node>` + `Mutex` + `Weak` cycle lint | `V1_GAP_INTERIOR_MUT` | **P08a `REJECT(E0407)`**, **P08b `ACCEPT [warn: W0420]`** | Interior mutability required for mutable shared graphs; `W0420` flags strong ref cycles so devs insert `Weak<T>` |
| **P09** | Async | Borrow local `buf` across `.await` (raw ptr vs re-borrow vs polled `PinFuture` move) | `V1_GAP_ASYNC_BORROW` | **P09a `REJECT(E0420)`**, **P09b `ACCEPT`**, **P09c `REJECT(E0421)`** | Zero dangling self-references even under C-backend struct moves |
| **P10** | Async | `TaskScope` `Sync` borrow vs detached borrow vs `!Send` `LocalShared` across threads | `ACCEPT` / `E0413` / `E0414` | **P10a `ACCEPT`**, **P10b `REJECT(E0413)`**, **P10c `REJECT(E0414)`** | Structured concurrency guarantees stack lifetimes; `Send`/`Sync` markers block data races |

---

## 3. Exact Execution Evidence

Command executed on 2026-12-16:

```text
$ python3 poc/exp_2b_ownership_model.py
PASS: All 22/22 sub-cases across 10 hard patterns verified under ADR-0004 v2.
Gaps exposed in v1: V1_GAP_VIEW (P02), V1_GAP_RET_BORROW (P03), V1_GAP_DISJOINT (P04), V1_GAP_INTERIOR_MUT (P08), V1_GAP_ASYNC_BORROW (P09).
```
*(Exit code: `0`; elapsed: `116 ms`.)*

---

## 4. Honest Limitations & Phase 04 Obligations

- **What this proves:** The **revised `ADR-0004` v2 rule set** is internally coherent across all 10 notoriously hard ownership patterns with zero `'a` lifetime annotations required in v0.1 user code.
- **What this does NOT prove:** This finite Python abstract model is **NOT** a mechanized Coq/Lean soundness theorem of the full Nexa grammar, nor does it cover higher-order nested views (`Option<view>` chaining), reborrowing through two layers of mutable pointers, or panic-drop unwinding interactions.
- **Phase 04 obligation:** Implement real CFG-based non-lexical/scoped borrow analysis (`nexa-borrow`) plus adversarial fuzz/negative tests covering nested reborrows, loops, partial struct moves, and `PinFuture` lowering in `nexa-mir`.
