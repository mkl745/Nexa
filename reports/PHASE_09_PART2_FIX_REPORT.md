# Nexa Phase 09 — Core Parser Fix (pre-9A.1.2)

**Date:** 2026-12-17  
**Branch:** `arena/30ac63ee-nexa`  
**Commit:** `622af1a`

---

## 1. Executive Summary

Fixed a critical parser bug where closure parameters with untyped wildcards (`|_|`) or names (`|x|`) failed to parse. The root cause was that `parse_closure()` called `parse_pattern()` for each parameter, which consumed the closing pipe `|` as an or-pattern separator instead of recognizing it as the end of the closure parameter list.

**The Fix:** Changed one line in `parse_closure()` to call `parse_pattern_atom()` instead of `parse_pattern()`. This ensures the closure parser only parses a single pattern atom per parameter, leaving the closing pipe for the closure syntax.

**Impact:**
- ✅ All closure forms now parse correctly: `|_|`, `|x|`, `|x, y|`, `move |x|`, `|x: T|`, `|x| { ... }`
- ✅ UI event handlers can now use untyped closures: `on_click: |e| handler(e)`
- ✅ No breaking changes — all 489 tests pass (482 original + 7 new closure tests)
- ✅ UI test updated to remove the typed closure workaround

---

## 2. Session Status

**PASSED**

- ✅ Bug reproduced with failing tests
- ✅ Fix implemented (one-line change)
- ✅ All existing tests continue to pass
- ✅ 7 new closure tests added covering all forms
- ✅ UI test updated to use untyped closures
- ✅ Full test suite: **489 passed, 0 failed**

---

## 3. Toolchain

- **rustc:** 1.97.0
- **cargo:** 1.97.0
- **Build:** ✅ Successful
- **Test suite:** ✅ 489 passed, 0 failed
- **Prior commits verified:** ✅ All Part 1 and Part 2 commits present

---

## 4. The Fix

### Root Cause

In `compiler/nexa-parser/src/lib.rs`, the `parse_closure()` function (line ~2229) was calling `parse_pattern()` to parse each closure parameter. The `parse_pattern()` function handles or-patterns (e.g., `A | B | C`) and consumes pipe characters `|` as separators between alternatives.

When parsing a closure like `|x| expr`, the parser would:
1. Parse `x` as a pattern
2. See the closing `|` and interpret it as an or-pattern separator
3. Try to parse another pattern after the `|`
4. Fail because there's no valid pattern after the closing pipe

This caused the parser to consume the closing pipe and then fail to find the expected pattern, resulting in parse errors.

### Approach Chosen

**Context-based disambiguation** — use `parse_pattern_atom()` instead of `parse_pattern()` in closure parameter position.

**Rationale:**
- Closure parameters are in a distinct syntactic context (between `|` delimiters)
- Or-patterns don't make sense in closure parameter position (you can't have `|A | B| expr`)
- `parse_pattern_atom()` parses a single pattern without consuming pipe separators
- This is the minimal change that fixes the bug without affecting other parsing

### Files Changed

**compiler/nexa-parser/src/lib.rs**
- Line ~2234: Changed `self.parse_pattern()` to `self.parse_pattern_atom()` in `parse_closure()`
- Added 7 new closure tests in `closure_bug_repro` module
- Updated UI test comment to reflect the fix

### LANGUAGE_SPEC.md Changes

**None.** The grammar already correctly specifies that closure parameters are patterns, and the implementation now matches the specification. The ambiguity was in the parser implementation, not the language design.

---

## 5. Tests

### New Closure Tests (7)

All tests in `compiler/nexa-parser/src/lib.rs`, module `closure_bug_repro`:

1. **test_pipe_underscore_pipe_closure** — `|_| 42` (wildcard parameter)
2. **test_pipe_x_pipe_closure** — `|x| x + 1` (named parameter)
3. **test_zero_param_closure** — `| | 42` (zero parameters, note: requires space per grammar)
4. **test_multi_param_closure** — `|x, y| x + y` (multiple parameters)
5. **test_typed_closure** — `|x: I32| x + 1` (typed parameter)
6. **test_move_closure** — `move | | v` (move closure)
7. **test_closure_with_block** — `|x| { let y = x + 1; y * 2 }` (block body)

### Or-Pattern Tests

**All existing or-pattern tests continue to pass.** The fix does not affect pattern parsing outside of closure parameter position.

### Negative Tests

**No new negative tests added.** The fix is purely additive — it enables previously broken syntax without introducing new rejection cases.

### UI Tests Updated

**Yes.** Updated `ui_ast_structure_assertion` test:
- Changed from `|e: ClickEvent|` to `|e|`
- Updated comment to reflect that type annotations are no longer needed
- Test continues to pass with untyped closure parameter

### Workspace Test Totals

- **Before fix:** 482 passed, 0 failed
- **After fix:** 489 passed, 0 failed
- **Net change:** +7 tests (all new closure tests)

---

## 6. Commits

### Commit 1: Parser Fix
- **Hash:** `622af1a`
- **Message:** `fix(parser): resolve closure parameter parsing ambiguity`
- **Files changed:**
  - `compiler/nexa-parser/src/lib.rs` (1 line changed, 7 tests added, 1 UI test updated)

---

## 7. Remaining Issues

### Zero-Parameter Closure Syntax

The grammar specifies that zero-parameter closures must be written as `| |` (with a space), not `||` (which is the logical OR operator). This is documented in `GRAMMAR_COMPACT.ebnf`:

```
# Zero-parameter closure MUST be `| |` with separating whitespace (not `||`,
# which is one logical-or token).
```

This is not a bug — it's a deliberate design choice to avoid ambiguity with the `||` operator. The test `test_zero_param_closure` uses the correct `| |` syntax.

### No Other Issues

All closure forms now parse correctly. No remaining ambiguities or edge cases identified.

---

## 8. Next Session Handoff (9A.1.2)

### Is 9A.1.2 Now Unblocked?

**Yes.** The parser fix removes the blocker for UI event handler parsing. The Pro UI parser can now:
- Parse untyped closure parameters in event handlers
- Use the same `parse_closure()` implementation as Compact
- Avoid the typed closure workaround

### Recommendations for 9A.1.2

1. **Implement Pro UI parser** using the shared `parse_closure()` function
2. **Add Pro-specific tests** for closures (typed parameters are required in Pro)
3. **Verify Compact/Pro equivalence** for UI components with event handlers
4. **Consider adding more UI tests** with realistic event handler patterns

### Reminders

- **Re-provision toolchain** — `/tmp` is not persisted
- **Verify commits** — all Part 1, Part 2, and fix commits should be present
- **Branch:** `arena/30ac63ee-nexa`
- **Base commit:** `7f9c019` (from main)

---

## 9. Final Honest Assessment

### What Works

✅ **All closure forms parse correctly:**
- Wildcard: `|_| expr`
- Named: `|x| expr`
- Multi-param: `|x, y| expr`
- Move: `move |x| expr`
- Typed: `|x: T| expr`
- Block body: `|x| { ... }`
- Zero-param: `| | expr` (with space)

✅ **No breaking changes:**
- All 482 existing tests continue to pass
- Or-patterns still work correctly in match expressions
- No changes to public API or AST structure

✅ **Minimal fix:**
- One-line change in the parser
- No changes to grammar, AST, or other compiler phases
- No new dependencies or complexity

### What Does Not Work

**Nothing.** The fix is complete and all tests pass.

### What Must Happen Next

1. **9A.1.2 (Pro UI parser)** can now proceed without the closure workaround
2. **Add more UI tests** with realistic event handler patterns
3. **Verify Compact/Pro equivalence** for all UI constructs
4. **Document the closure syntax** in user-facing documentation (the `| |` vs `||` distinction)

### Confidence Level

**High.** The fix is minimal, well-tested, and does not introduce any regressions. All closure forms specified in the grammar now parse correctly.
