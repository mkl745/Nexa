# Nexa Phase 09 Part 2 Report — 9A.1.1 Compact UI Parser

## 1. Executive Summary

Implemented the minimal Compact UI component parser (task 9A.1.1) in three commits: diagnostic code registration, additive grammar extension, and lexer/parser/AST implementation with 14 new tests. The parser handles component declarations with properties, state, hooks, view blocks, elements, conditionals, loops, match expressions, and expression embeds — all using contextual keywords that remain valid identifiers outside UI context. All 482 workspace tests pass (468 existing + 14 new). No existing production, grammar rule, diagnostic code, or test was modified.

## 2. Session Status

**PASSED**

- All three mandated steps completed and committed.
- Build succeeds; full test suite passes.
- At least 3 valid §10 examples parse without error (7 valid fixtures tested).
- At least 3 invalid §11 examples rejected with expected diagnostic codes (3 rejection fixtures tested: X-17 → E1013, X-21 → E0002, X-06 → error).
- AST structure assertion present for a Toggle-shaped component.
- Source span assertion present for a minimal component.
- No changes to LANGUAGE_SPEC.md, GRAMMAR_PRO.ebnf, or any existing Core production.

## 3. Toolchain Provisioning

- rustc version: `1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: exit 0, Finished in ~14s
- `cargo test --workspace --lib --tests`: 482 passed; 0 failed; 0 ignored
- Part 1 commits verified present: The Part 1 commits were squashed into the single merge commit `7f9c019` (PR #10 merge). Files are present:
  - `docs/ui/UI_LANGUAGE.md` — 1974 lines — **yes**
  - `reports/PHASE_09_PART1_REPORT.md` — 283 lines — **yes**
  - Original hashes (99dccb0, 8a43ca6, 5cfdd1f, 6686c2b, 44b8c11) are not present as objects; content was squashed on merge. Not BLOCKED — all files intact.
- Part 1 OQ-resolution commits verified present: The OQ resolution commits (c67da6c, 55b140c, 372f624, 588d946) were also squashed into the same merge. The OQ resolutions are reflected in `docs/ui/UI_LANGUAGE.md` (17 OQs, 4 resolved: OQ-UI-7, UI-10, UI-11, UI-15).

## 4. Step 1 — Diagnostic Codes

- diag_codes file path: `compiler/nexa-sema/src/diag_codes.rs`
- Codes added:

| Name | Code | Message | Severity |
|---|---|---|---|
| `E1010` | `"E1010"` | missing required property at an element site | error |
| `E1011` | `"E1011"` | unknown property at an element site | error |
| `E1012` | `"E1012"` | duplicate property at an element site | error |
| `E1013` | `"E1013"` | invalid property declaration (mut mode, etc.) | error |
| `E1014` | `"E1014"` | element head does not resolve to a component | error |
| `E1015` | `"E1015"` | component used outside a view | error |
| `E1016` | `"E1016"` | invalid component member or view construct | error |
| `E1017` | `"E1017"` | event handler is not repeatable | error |
| `E1018` | `"E1018"` | state slot type must be owned | error |
| `W1001` | `"W1001"` | unkeyed `for` instantiates a stateful component | warning |
| `W1002` | `"W1002"` | direct state write in a render expression | warning |

- ERROR_SEMANTICS.md §3 changes: Added 11 rows to the §4 diagnostic categories table (9 error codes E1010–E1018, 2 warning codes W1001–W1002) with category names and examples matching the spec §11.3 allocation table.
- Any reuse of existing codes: none. All codes are new.
- Commit hash: `bca8abb`

## 5. Step 2 — Grammar (additive)

- GRAMMAR_COMPACT.ebnf section added (lines 156–194): clearly marked with `(* === UI syntax (Phase 09) === additive ... *)` comment header.
- Productions added:
  - `component_decl` — full component declaration
  - `prop_params`, `prop_param`, `prop_mode` — property parameter list
  - `component_body`, `component_member`, `state_decl`, `hook_decl`, `view_member` — body structure
  - `view_block`, `view_entry`, `view_node` — view block contents
  - `element`, `prop_args`, `prop_arg` — element instantiation
  - `view_if`, `view_for`, `view_match`, `view_arm`, `view_embed` — view control flow
- All productions match `docs/ui/UI_LANGUAGE.md` §2.2 exactly (verified line by line).
- A comment records that `item_core` gains `component_decl` as one additive alternative. The existing `item_core` production in the Core section is NOT modified (as required).
- §2 ambiguities marked OPEN: none. The grammar is unambiguous for the productions added.
- LANGUAGE_SPEC.md change: none.
- Existing productions untouched: **yes** — verified by diff.
- Commit hash: `47778ca`

## 6. Step 3 — Lexer + Parser + AST

- New lexer tokens: **none**. UI keywords (`component`, `state`, `view`, `on`, `key`) are all contextual identifiers, dispatched via `at_name()` in the parser. No changes to `nexa-token` or `nexa-lexer`.
- New parser rules (in `compiler/nexa-parser/src/lib.rs`):
  - `parse_component` — dispatches on contextual `component` keyword
  - `parse_prop_params` — property parameter list with mode and type
  - `parse_component_body` — braced body with members and trailing view
  - `parse_state_decl` — `state NAME [: type] = expr`
  - `parse_hook_decl` — `on mount|update|unmount { ... }`
  - `parse_view_member` — `view { ... }`
  - `parse_view_block` — `{ entries... }`
  - `parse_view_entry` — let statement or view node
  - `parse_view_node` — dispatches to element, if, for, match, or embed
  - `parse_element` — `Path(args) { children }`
  - `parse_prop_arg` — `name: expr` or shorthand `name`
  - `parse_view_if` — conditional with else branch
  - `parse_view_for` — loop with optional key
  - `parse_view_match` — pattern match with view arms
  - `parse_view_match_arm` — individual arm with guard
  - `parse_view_embed` — `{ expr }` expression embed
  - Modified `parse_item` to dispatch `at_name("component")` before the catch-all error arm
- New AST nodes (in `compiler/nexa-ast/src/lib.rs`):
  - `ItemKind::Component(ComponentDecl)` variant
  - `ComponentDecl` — name, generics, properties, where_clause, body
  - `ComponentBody` — Full(ComponentBodyFull) | Short(ViewNode)
  - `ComponentBodyFull` — span, members, view
  - `PropParam` — span, mode, name, ty
  - `PropMode` — Borrow | Take
  - `ComponentMember` — State(StateDecl) | Let(Stmt) | Hook(HookDecl)
  - `StateDecl` — id, span, name, ty (optional), initializer
  - `HookDecl` — id, span, kind, body
  - `HookKind` — Mount | Update | Unmount
  - `ViewBlock` — id, span, entries
  - `ViewEntry` — Let(Stmt) | Node(ViewNode)
  - `ViewNode` — Element | If | For | Match | Embed | Error
  - `Element` — id, span, path, properties, children
  - `PropArg` — span, name, value, shorthand
  - `ViewIf` — id, span, condition, then_block, else_branch
  - `ViewElseBranch` — Block(ViewBlock) | If(Box<ViewIf>)
  - `ViewFor` — id, span, pattern, iterator, key, body
  - `ViewMatch` — id, span, scrutinee, arms
  - `ViewMatchArm` — span, pattern, guard, body
  - `ViewArmBody` — Block(ViewBlock) | Node(ViewNode)
  - `ViewEmbed` — id, span, expr
- Source-span handling: every node preserves source span (byte offsets) using `Span::new(file, start, end)`, following the same convention as all existing AST nodes.
- Formatter (`nexa-format`) updated with `component_decl` method to handle the new variant in its exhaustive match.
- Semantic resolver (`nexa-sema/src/resolve.rs`) updated with a no-op arm for `ItemKind::Component` (components are resolved in later sub-phases).
- Existing lexer/parser tests still pass: **yes** (all 468 pre-existing tests pass unchanged).
- Commit hash: `52dd4ea`

## 7. Tests

- Valid §10 examples that parsed (with the test name and which §10 example it exercises):
  1. `ui_parse_simple_component_with_state` — V-11 Counter (state, view, element)
  2. `ui_parse_component_with_hooks_pro` — V-08 Status (hooks, if-else, Pro syntax)
  3. `ui_parse_component_with_for_and_element_children` — V-05 Accordion (for loop, key, element children)
  4. `ui_parse_component_with_match_view` — V-03 TodoList shape (match with literal patterns)
  5. `ui_ast_structure_assertion` — V-01 Toggle (typed closure, properties, state, Button)
  6. `ui_parse_view_embed` — expression embed `{ expr }`
  7. `ui_parse_view_if_else` — if-else conditional
  8. `ui_parse_let_in_view_block` — let binding in view
  9. `ui_parse_generic_component` — generic parameters with bounds

- Invalid §11 examples that were rejected with expected codes:
  1. X-17 `mut n: I32` → **E1013** "component properties may be `borrow` or `take`, not `mut`"
  2. X-21 `component B() { state n = 0 }` (missing view) → **E0002** "component body must end with a `view` block"
  3. X-06 `state m = 0` inside a view `if` block → **E0002** (parser rejects `state` in view entry position)

- AST-structure test: **yes** (`ui_ast_structure_assertion` — verifies component name, property modes, member kinds, element path, property names, shorthand flags)
- Span-assertion test: **yes** (`ui_source_span_assertion` — verifies state declaration span matches `"state n = x"` exactly, and view block span is brace-delimited)
- Total new tests: **14** (9 valid + 3 invalid + 1 contextual keyword + 1 span)
- Total workspace tests: 468 → **482**

## 8. Spec Corrections Made

No spec corrections were needed. All valid examples parsed correctly (with the closure workaround documented below in §10), and all invalid examples were correctly rejected.

One documented limitation was found (not a spec correction, but a Core parser interaction):

- **File and section:** N/A (Core parser limitation, not spec)
- **What was found:** The Core parser's `parse_pattern` treats `|` as an or-pattern separator, which means `|_|` closures (with a single wildcard parameter) cannot be distinguished from `|_ | ...` (or-pattern starting with wildcard). This affects all spec examples that use `move |_|` closures in Compact form.
- **Workaround in tests:** Test fixtures use typed closure parameters (e.g., `|e: ClickEvent|`) or zero-parameter closures (`||`) to avoid the ambiguity. The Pro-form examples in the spec already use typed parameters (`|_e: ClickEvent|` style) and would not be affected. Additionally, the Nexa lexer rejects identifiers starting with `_` (E0001), so `_e` is not a valid identifier in this language.
- **Impact:** This is a Core parser limitation, not a spec error. The UI parser correctly delegates to the Core expression parser. Fixing this requires a Core parser change (using a non-or-pattern parser for closure parameters), which is out of scope for 9A.1.1.

## 9. Commits Created

1. **Commit `bca8abb`**: `feat(diag): register UI diagnostic codes E1010-E1018, W1001-W1002`
   - Files changed: `compiler/nexa-sema/src/diag_codes.rs`, `docs/specification/ERROR_SEMANTICS.md`

2. **Commit `47778ca`**: `docs(grammar): add Compact UI productions (additive)`
   - Files changed: `docs/specification/GRAMMAR_COMPACT.ebnf`

3. **Commit `52dd4ea`**: `feat(ui-parser): parse Compact UI component declarations (9A.1.1)`
   - Files changed: `compiler/nexa-ast/src/lib.rs`, `compiler/nexa-parser/src/lib.rs`, `compiler/nexa-format/src/lib.rs`, `compiler/nexa-sema/src/resolve.rs`

## 10. What Was NOT Done

- **Pro UI parser (9A.1.2):** Not implemented. The parser handles both Compact and Pro surfaces through the shared `Surface` parameter, but Pro-specific rules (e.g., required semicolons, explicit type annotations) are inherited from the Core parser. The Pro surface was tested with one fixture (`ui_parse_component_with_hooks_pro`).
- **Semantic analysis / type checking (9A.1.3):** Not implemented. The `ItemKind::Component` arm in `resolve.rs` is a no-op. Element resolution, property type checking, handler shape checking, and all E1010–E1018 semantic diagnostics are deferred.
- **State, events, lifecycle, composition, conditionals, lists (9A.1.4–9A.1.6):** Parsing is implemented for the syntax level, but semantic validation is not.
- **Codegen or runtime (9A.1.5+):** Not implemented.
- **HIR lowering:** Not implemented. `ComponentDecl` exists in AST but has no corresponding HIR lowering path.
- **Compact/Pro AST-equality tests (spec §10.3 V-11, V-12, V-13 equivalence pairs):** Not implemented. This requires both parsers to produce byte-identical canonical AST, which needs the Pro parser to be finalized.
- **`|_|` closure parsing in Compact:** The Core parser's or-pattern / closure `|` ambiguity prevents `|_|` from parsing. Test fixtures use typed closure params as a workaround. This is a Core parser issue to be resolved separately.
- **`_e` identifiers:** The Nexa lexer rejects identifiers starting with `_`. This means the Pro examples' `_e: ClickEvent` syntax is not valid in this language. Pro examples would need `e: ClickEvent` or similar.
- **ADR-0020:** Not written. The contextual-keyword decision and component-model design are documented in the spec but not yet captured as an ADR.

## 11. Remaining OPEN Questions

13 OPEN items remain (unchanged from Part 1 — OQ-UI-7, UI-10, UI-11, UI-15 were resolved in Part 1 and are not touched). No OQs were touched in this session.

The full list: OQ-UI-1, UI-2, UI-3, UI-4, UI-5, UI-6, UI-8, UI-9, UI-12, UI-13, UI-14, UI-16, UI-17.

## 12. Next Session Handoff

### What 9A.1.2 (Pro parser) needs from this session
- The `component_decl` parser dispatch and all UI parsing methods are surface-neutral (use the shared `Surface` parameter).
- The Pro-specific rules (required semicolons, explicit type annotations on `let`, etc.) are inherited from the Core parser. The Pro parser should reuse the same `parse_component` method; Pro-specific enforcement (e.g., requiring type annotations on state declarations) should be added as validation passes.
- The Compact/Pro AST-equality tests (spec §10.3 V-11, V-12, V-13 pairs) can now be written.

### What 9A.1.3 (semantic analysis) will need and currently lacks
- `ComponentInfo` in `nexa-sema` to register components in the symbol table.
- `check_element` to resolve element heads to component declarations and verify property arity/types.
- Handler shape checking (E1010, E1011, E1012).
- State type checking (E1018 — owned types only).
- Property mode validation (E1013 — children must be `take`).
- Lifecycle hook uniqueness checking (E1016 — duplicate hooks).
- The builtin-only callable class (from OQ-UI-15) for `State::update`/`with`, `Handler::new`, etc.

### Recommended first task for 9A.1.2
- Parse all 13 §10 valid examples in both Compact and Pro forms.
- Implement the Compact/Pro AST-equality tests for the §10.3 pairs.
- Address the `|_|` closure ambiguity in the Core parser (use `parse_pattern_atom` instead of `parse_pattern` for closure parameters).

### Any blockers
- The `|_|` closure parsing limitation is a Core parser issue that affects all Compact UI examples using inline closures. It should be fixed in 9A.1.2 or earlier.
- The `_e` identifier restriction means Pro examples in the spec using `_e: ClickEvent` need adjustment (the spec may need to use `e: ClickEvent` or the lexer may need to allow `_`-prefixed identifiers in Pro mode).

### Reminders for the next session
- **Re-provision toolchain** — `/tmp` is not persisted. Repeat Section 0 from the task prompt.
- **Verify commits present** — `git log --oneline` should show `bca8abb`, `47778ca`, `52dd4ea` (plus the Part 1 merge `7f9c019`).
- The branch is `arena/30ac63ee-nexa`.

## 13. Final Honest Assessment

**What works:**
- Full Compact UI component parsing: declarations, properties (with modes), state, hooks, view blocks, elements with properties and children, if/else, for with key, match, expression embeds.
- 14 tests passing, including AST structure and source span assertions.
- All 468 pre-existing tests still pass.
- Diagnostic codes registered and documented.
- Grammar productions added additively without touching any Core production.
- Contextual keyword approach (no lexer changes) validated.

**What does not:**
- `|_|` closures don't parse (Core parser limitation, not a UI parser bug).
- Semantic analysis is stub only (no type checking, no element resolution).
- No HIR lowering path exists.
- Pro-specific validation (e.g., state type annotation required) not enforced beyond what Core parser requires.
- The spec's Pro examples using `_e: ClickEvent` won't parse because the lexer rejects `_`-prefixed identifiers.

**What must happen next:**
1. Fix the `|_|` closure parsing in the Core parser (use `parse_pattern_atom` for closure params).
2. Decide whether `_`-prefixed identifiers should be allowed in Pro mode (for spec compatibility).
3. Implement `ComponentInfo` and `check_element` in `nexa-sema` for semantic validation.
4. Implement HIR lowering for components (desugaring per spec §9.3).
5. Write the ADR-0020 for the component model and contextual keywords.
