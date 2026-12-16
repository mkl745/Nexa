# ADR-0004: Staged GC-Free Ownership & Memory Model (v2 — Revised Post Exp 2B)

- **Status:** Accepted (v2 Revised & Model-Checked — **OQ-2 Design Gate Cleared**; Phase 04 `nexa-borrow` implementation pending)
- **Date:** 2026-12-16 (v2 revised after [Exp 2B](../specification/EXP_2B_OWNERSHIP_WALKTHROUGH.md))

## Context

Nexa aims to serve **both** systems/native-library/Android-NDK workloads (predictable latency, small `.so`, seamless C ABI embedding, zero GC pause) **and** rapid application/agent authoring (low annotation noise).

An initial v1 proposal ("move-by-default + `borrow`/`mut`/`take`, structs own fields, no `'a` lifetimes, `Shared<T>`") was tested against **10 hard ownership patterns** in **Experiment 2B** (`poc/exp_2b_ownership_model.py`). **Five concrete gaps were exposed** (`V1_GAP_VIEW`, `V1_GAP_RET_BORROW`, `V1_GAP_DISJOINT`, `V1_GAP_INTERIOR_MUT`, `V1_GAP_ASYNC_BORROW`), prompting this **v2 revision before Phase 04 proceeds**.

## Decision (v2 — Authoritative)

Adopt a **Value-First, GC-Free, Staged Ownership Model** inspired by **Swift 6 (`~Copyable` + `borrowing`/`inout` + `consuming`)** and **Rust (RAII + interior mutability + `Send`/`Sync`)**:

1. **Move-by-default** for non-`Copy` owning types (`String`, `Vec<T>`, `File`, handles); trivial POD types implement `Copy`.
2. **Deterministic RAII `Drop`** at lexical scope exit in reverse order + explicit `defer`. **Recursive owned containers in `nxr-core` (e.g., linked lists/trees) MUST implement iterative `Drop`** to prevent stack overflow on deep graphs (P07).
3. **Scoped Parameter Ownership Modes (zero pervasive `'a` lifetime annotations in v0.1):**
   - `borrow` (default immutable shared borrow for call duration)
   - `mut` (exclusive mutable borrow — Law of Exclusivity blocks aliasing)
   - `take` (consuming ownership transfer into callee)
4. **Second-Class `view(owner)` Handles *(NEW in v2 — fixes P02)*:** Borrowing iterators (`VecIter`) and slice views are non-`Copy`, non-`Send`, non-`Sync` scoped handles tied to a single named owner place. They **cannot** be stored in general owned structs or escape the owner's lexical scope (`E0412`).
5. **Single-Source Return-Borrow Elision & Disjoint Projections *(NEW in v2 — fixes P03 & P04)*:**
   - Returning a `borrow` derived unambiguously from **one** `borrow`/`mut` parameter (e.g., `first_word(s: borrow str) -> borrow str`) is accepted automatically.
   - Returning borrows to locals (`E0410`) or ambiguously selecting across multiple borrow parameters (`E0411`) is rejected with a suggestion to return an owned value (union-region annotations deferred post-v0.1).
   - `nxr-core` provides audited **disjoint mutable projection primitives** (`split_at_mut`) returning scoped non-overlapping mutable view pairs while locking the parent until both views drop (`E0405`).
6. **Closure Capture Modes *(Clarified in v2 — P05 & P06)*:**
   - Non-escaping (`scoped`) closures (default for `borrow` closure params) may borrow locals mutably/immutably under exclusivity.
   - Escaping closures (returned or stored) **MUST** use `move` capture (or `Shared<LocalCell<T>>` / `Shared<Mutex<T>>`); escaping borrow capture fails with `E0412`.
7. **Heap, Shared Ownership & Interior Mutability *(NEW in v2 — fixes P08)*:**
   - `Box<T>` (unique), `Shared<T>` (`Arc`, `Send+Sync` if `T: Send+Sync`), `LocalShared<T>` (`Rc`, `!Send !Sync`), `Weak<T>` (cycle breaker), and `Arena<T>`.
   - **Mandatory interior mutability cells:** `RefCell<T>` / `LocalCell<T>` (`!Sync`, runtime borrow check panic on alias conflict) and `Mutex<T>` / `Atomic<T>` (`Sync`). Mutating through `Shared<T>` without a cell is rejected (`E0407`).
   - Compiler lint **`W0420`** warns on strong `Shared<T>` type-graph cycles and recommends `Weak<T>` back-edges; debug builds report leaked cycles at exit.
8. **Cross-`.await` Async Borrow Safety *(NEW in v2 — fixes P09 & aligns [ADR-0011](ADR-0011-concurrency-model.md))*:**
   - Default relocatable future mode (required for safe C-backend struct moves) **forbids raw local borrows across `.await`** (`E0420`), guiding users to re-borrow after `.await` or store indices/handles.
   - Opt-in self-referential futures lower to **`PinFuture` (`~Move` after first poll)** — moving a polled future fails with `E0421`.
9. **Raw pointers (`*const T`, `*mut T`)** remain restricted exclusively to `unsafe` blocks / FFI.

## Alternatives Considered

- **Stop-the-world Tracing GC (Go/Java/Dart):** Rejected — compromises systems/embedded/library roles, adds VM runtime weight, complicates embedding inside Android ART processes.
- **Full Rust Lifetime Calculus (`<'a, 'b: 'a>`) from Day 1:** Rejected for v0.1 — adds heavy annotation tax in Compact syntax and slows MVP 1 massively.
- **Leave v1 rules unrevised:** Rejected — Exp 2B proved v1 failed P02, P03, P04, P08, and P09!
- **Invisible Universal ARC without interior mutability:** Rejected — hides atomic refcount cost and still fails data-race safety.

## Evidence & Gate Status

- **Model Check:** `python3 poc/exp_2b_ownership_model.py` → **`PASS: All 22/22 sub-cases across 10 hard patterns verified under ADR-0004 v2.`**
- **Full Walkthrough:** [docs/specification/EXP_2B_OWNERSHIP_WALKTHROUGH.md](../specification/EXP_2B_OWNERSHIP_WALKTHROUGH.md).
- **Gate Cleared?** **YES — OQ-2 Design Gate Cleared** *(with explicit scope note: this finite Python abstract checker validates the design rules; full CFG-based Rust implementation and mechanized soundness tests remain Phase 04 `nexa-borrow`).*
