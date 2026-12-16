# MIR Optimization Pipeline (Phase 05)

`compiler/nexa-mir/src/opt.rs` implements a deterministic, semantics-preserving
optimization pipeline over verified MIR. All passes strictly preserve checked
arithmetic, runtime safety traps, drop ordering, and `defer` semantics.

## Optimization levels

| Level | CLI flags | MIR passes | C compiler flag |
| --- | --- | --- | --- |
| `OptLevel::O0` | default (debug), `--opt-level 0` | None (verify only) | `-O0` |
| `OptLevel::O1` | `--opt-level 1` | Local scalar/CFG cleanup (fixed point, no inlining) | `-O1` |
| `OptLevel::O2` | `--release`, `--opt-level 2` | `O1` passes + bounded inlining + second cleanup round | `-O2` |

After optimization completes, `optimize_mir` re-runs `verify_mir` on the
transformed `MirProgram` before returning `VerifiedMir`, ensuring no pass can
violate CFG, type, initialization, ownership, or reference invariants.

## Implemented passes

1. **Constant folding** (`constants_folded`):
   - Evaluates pure unary/binary/checked-binary operations on `MirConst`
     operands.
   - `int_bounds(bits, signed)` handles full 128-bit width safely
     (`if bits == 128 { i128::MIN }`, `u128::MAX`).
   - **Never folds away traps**: overflowing checked ops, division/remainder by
     zero, `MIN / -1`, and out-of-range shifts are left intact so the
     subsequent `Assert` panic still fires identically to `-O0`.
   - Floating-point folding follows strict IEEE-754 (no fast-math
     reassociation); codegen passes `-fno-fast-math`.
2. **Algebraic simplification** (`ops_simplified`):
   - Integer identities that preserve overflow and trap semantics (e.g.,
     `x + 0`, `x - 0`, `x * 1`, `x & ~0`, `x | 0`, `x ^ 0`, `!!b`).
   - Does **not** fold `x * 0 -> 0` or `x & 0 -> 0` if `x` has side effects
     (operands in MIR are pure `Place`/`Const` reads, and `Move` of `!Copy` is
     never discarded).
3. **Copy propagation** (`copies_propagated`):
   - Within a basic block, replaces reads of `Copy(dst)` with `Copy(src)` when
     `dst = Use(Copy(src))` is live and neither `dst` nor `src` (nor any
     aliased/address-taken local) has been overwritten.
4. **Local CSE** (`cse_eliminated`):
   - Eliminates redundant identical pure `Rvalue` evaluations within a basic
     block when input locals are unmutated and not address-taken.
5. **Branch folding** (`branches_folded`):
   - Simplifies `SwitchInt` on a constant discriminant to `Goto(target)`.
   - Simplifies `Assert { cond: const true, expected: true, target }` (and
     `false`/`false`) to `Goto(target)`. Always-failing asserts are kept as
     `Assert` so the runtime panic message and line location remain intact.
6. **CFG cleanup** (`blocks_merged`, `blocks_removed`):
   - Removes basic blocks unreachable from `bb0`.
   - Merges `bbA -> Goto(bbB)` when `bbB` has a single predecessor (`bbA != bbB`).
   - Threads trivial jump-only blocks where safe.
7. **Dead store / dead statement elimination** (`dead_stmts_removed`):
   - Removes pure `Assign` statements to unused, non-return, non-address-taken
     locals (and `Nop` statements). Never removes `Call`, `Drop`,
     `StorageLive`, `StorageDead`, or writes through pointers/references.
8. **Bounded inlining** (`calls_inlined`, `-O2` only):
   - Inlines `Callee::Direct` calls to non-recursive, non-`async`, internal
     functions that satisfy strict size budgets:
     - callee has `<= 3` basic blocks,
     - callee has `<= 16` statements,
     - at most `4` calls inlined per caller (preventing exponential code bloat).
   - Remaps callee locals, blocks, and return place into the caller, strips
     inner `StorageLive`/`StorageDead` on remapped non-parameter locals, and
     brackets the inlined region with balanced outer `StorageLive` (at entry)
     and `StorageDead` (at exit) so `verify_mir` ownership/storage invariants
     always hold.

## Telemetry (`OptStats`)

`optimize_mir` returns `OptStats` with nine exact counters (also recorded in
`ArtifactMetadata` JSON via `--emit-meta`):

- `constants_folded`
- `ops_simplified`
- `copies_propagated`
- `cse_eliminated`
- `branches_folded`
- `blocks_merged`
- `blocks_removed`
- `dead_stmts_removed`
- `calls_inlined`

## Measured effect & differential verification

- `compiler/nexa-codegen-c/tests/native_tests.rs` compiles and runs all 7
  native examples under `-O0`, `-O1`, and `-O2` with AddressSanitizer and
  UndefinedBehaviorSanitizer enabled, asserting identical stdout and exit code
  across all optimization levels.
- `compiler/nexa-mir/tests/mir_tests.rs` verifies both that optimizations reduce
  foldable/inlineable code (`OptStats` non-zero) and that overflowing constant
  arithmetic is *not* folded away.
- On `benchmarks/workloads/fib30.nx` (recursive `fib(30)` plus a 100,000-step
  loop calling `step`), median runtime drops from **42.25 ms** (`-O0`) to
  **5.99 ms** (`-O1`) to **5.28 ms** (`-O2`, **8.0×** faster; see
  `reports/PHASE_05_REPORT.md` and `benchmarks/results/phase05_baseline.json`).
