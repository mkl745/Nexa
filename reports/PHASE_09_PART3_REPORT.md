# Nexa Phase 09 Part 3 Report — 9A.1.2 Pro UI Parser

## 1. Executive Summary

Implemented 9A.1.2, the Pro-surface UI component parser, in three commits: (1) additive Pro UI productions in `GRAMMAR_PRO.ebnf`, (2) spec example corrections in `docs/ui/UI_LANGUAGE.md`, (3) Pro UI parsing rules in the shared parser plus 30 new tests in `compiler/nexa-parser/tests/ui_pro.rs`.

The Pro surface produces the **same AST nodes** as the Compact parser (`ComponentDecl`, `PropParam`, `StateDecl`, `HookDecl`, `ViewBlock`, `Element`, `PropArg`, `ViewIf`, `ViewFor`, `ViewMatch`, `ViewEmbed`) using the same parse functions; the Pro rules of `UI_LANGUAGE.md` §3.1/§3.2 are enforced only when `self.surface.pro()`. No AST field was added. The Compact parser body was not modified for Compact (every new branch is guarded by `surface.pro()`), and all 489 pre-existing workspace tests still pass. Tests total 489 → 519 (all passing).

Direct answers:

- Valid Pro examples from §10.2 parsed: **V-07, V-08, V-09, V-10** (all four) plus §3.3 P-A/P-B/P-C.
- Compact/Pro equivalence tests: **V-11, V-12, V-13** (§10.3) all pass on the shared AST fields (canonical comparison ignoring spans, and normalising exactly the four documented §3.1 surface differences listed in §7 below).
- Invalid §11 Pro examples rejected at the parser: **X-17 → E1013**, **X-25 → E0002**, **X-21 → E0002**, **X-06 → E0002**.
- Closure regression in Pro UI: **yes** — typed `move |e: ClickEvent|` parses in Pro; untyped `move |e|` parses in the Mixed/Pro-shaped UI syntax (and is rejected by Pro itself, as §3.1 requires explicit closure parameter types).
- Two documentation defects in the spec's own examples were found and fixed (see §8): `_e` closure parameter names (illegal identifier per LANGUAGE_SPEC §2.4) and missing `;` on Compact `use` lines (illegal per the Core `use_decl` production).

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS**

All four mandated steps are complete and committed; build and full test suite pass. The documented limitations are:

1. The spec's Pro examples used `_e` as a closure parameter name, which the lexer rejects (LANGUAGE_SPEC §2.4: `_` only as wildcard/discard). The examples were corrected to `e` in commit `b54062f`; the parser was not changed to accept `_e` (that would be a Core lexical rule change).
2. `view_entry = let_stmt | view_node, ";"` in §3.2 is precedence-ambiguous when read as EBNF: the `;` syntactically binds only to `view_node`. The implementation applies the §3.1 prose rule ("each entry terminated by `;`") uniformly to `let` entries too. Recorded as a clarification, not a behavioural surprise, and noted in both the grammar comment and §8 below.
3. `use ui::{State, ClickEvent}` without `;` appears throughout the spec (all surfaces). The Core parser requires `;` after imports in both surfaces (`GRAMMAR_COMPACT.ebnf`/`GRAMMAR_PRO.ebnf` `use_decl` both end in `";"`), so the spec examples were corrected to include `;`. This was a documentation bug only; no parser change.
4. `X-07`'s `|_| log(label)` (non-`move` closure) parses — its rejection is a semantic (E0412) rule, out of 9A.1.2 scope; not tested here.

## 3. Toolchain Provisioning

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- Toolchain source: `arena-rust-toolchain[all]==1.97.0` PyPI wheels (data1–data3), unpacked as in Section 0. `rustc --version` succeeded.
- `cargo build --offline -p nexa`: exit 0 (Finished `dev` profile)
- `cargo test --workspace --lib --tests`: **489 passed; 0 failed; 0 ignored** at session start (baseline), **519 passed; 0 failed; 0 ignored** at HEAD.
- Prior commits verified present: The repository is a shallow clone whose single commit is the squashed merge `1a1c6a7` ("Merge pull request #11 from mkl745/arena/30ac63ee-nexa") that contains all Part 1, OQ-resolution, Part 2 and closure-fix work. Verified by file content rather than individual hashes:
  - `docs/ui/UI_LANGUAGE.md` — 1974 lines, 17 OQs with 4 resolved (OQ-UI-7, 10, 11, 15) — **yes**
  - `reports/PHASE_09_PART1_REPORT.md`, `reports/PHASE_09_PART2_REPORT.md`, `reports/PHASE_09_PART2_FIX_REPORT.md` — **yes**
  - `docs/specification/GRAMMAR_COMPACT.ebnf` UI section (lines 156–193, marked `(* === UI syntax (Phase 09) === additive ... *)`) — **yes**
  - `compiler/nexa-sema/src/diag_codes.rs` E1010–E1018, W1001–W1002 + `docs/specification/ERROR_SEMANTICS.md` rows — **yes**
  - Compact UI parser (`parse_component` etc.) and UI AST nodes in `compiler/nexa-ast/src/lib.rs` — **yes**
  - Closure `|` fix: `parse_closure` calls `parse_pattern_atom` and `closure_bug_repro` tests exist — **yes**
- Closure `|` fix verified present: **yes** (`closure_bug_repro` tests pass; `|_|`, `|x|`, `| |` parse).

## 4. Step 1 — GRAMMAR_PRO.ebnf (additive)

- Section added (line numbers): line 139 to end of file (file is 193 lines; the added section is 55 lines including the comment header).
- Productions added (same names and structure as the Compact UI section):
  - `component_decl` (no `= view_node` short form — Pro-only difference)
  - `prop_params`, `prop_param`, `prop_mode`
  - `component_body`, `component_member`, `state_decl` (explicit `: type` + trailing `;`), `hook_decl`, `view_member`
  - `view_block`, `view_entry`, `view_node`
  - `element`, `prop_args`, `prop_arg` (`NAME ":" expr` only — no shorthand)
  - `view_if`, `view_for`, `view_match`, `view_arm`, `view_embed`
- §3 ambiguities marked OPEN: none. One **clarification** recorded in a grammar comment (not an invented production): `view_entry = let_stmt | view_node, ";"` binds `;` only to `view_node` in strict EBNF, while the §3.1 Pro rule says every entry (including `let`) is terminated by `;`. The production text is kept verbatim from §3.2; the implementation applies the prose rule (a `let` entry without `;` is rejected with E0002). Question for a future spec edit: should §3.2 be written `view_entry = ( let_stmt | view_node ), ";"` with `let_stmt`'s own `";"` dropped in the view context? (No new OQ opened; this is an editorial fix.)
- Differences from GRAMMAR_COMPACT.ebnf UI section (all intentional per §3.1/§3.2):
  1. No `= view_node` short form (`component_decl` always ends in `component_body`).
  2. `state_decl` requires `: type` and a trailing `;`.
  3. `component_body` has no `separator` production: `state_decl`/`let_stmt` carry `;`, hooks and `view` end with a block.
  4. `view_entry` is `;`-terminated (the §3.2 terminator rule replacing §2.2 rule 4).
  5. `prop_arg` has no shorthand `NAME` alternative (X-25).
  - Component header structure (`"component", NAME, [generic_params], "(", [prop_params], ")", [where_clause], ...`) is identical; `item` above already supplies `attribute*` and `visibility?` for both surfaces, so no Pro-only visibility production was needed or added.
- Existing productions untouched: **yes** — verified by `git show --stat` (56 insertions, 0 deletions on `GRAMMAR_PRO.ebnf`; no existing line changed or reordered). `item_core` gains `component_decl` as an additive alternative, documented in a comment exactly as in the Compact file.
- Commit hash: `bcbe7de`

## 5. Step 2 — Lexer

- Changes made: **none required**.
  - `component`, `state`, `view`, `on`, `mount`, `update`, `unmount`, `key` are already handled as contextual identifiers by `at_name()` in the parser (Part 2 design; the Pro lexer is the same lexer as Compact — one token set per LANGUAGE_SPEC §2.4).
  - `pub` at item level is an existing reserved keyword token (`TokenKind::Pub`), already consumed by `parse_item` before item kind dispatch; no Pro-specific visibility token is needed (§3.2 keeps visibility on `item`, shared with Compact).
  - `borrow` is a contextual identifier (`at_name("borrow")`) handled in `parse_prop_params`/`parse_params`/`parse_type`; `take` is an existing keyword token. Both already used by the Compact UI parser.
  - `;` is an existing token.
- Contextual handling preserved: **yes** (no lexer or token file touched).
- Existing lexer tests still pass: **yes** (all 489 pre-existing tests pass).
- Commit hash: no commit — no change.

## 6. Step 3 — Pro UI Parser

- New parser functions: **none added** — the Pro surface reuses the existing surface-neutral functions `parse_component`, `parse_prop_params`, `parse_component_body`, `parse_state_decl`, `parse_hook_decl`, `parse_view_member`, `parse_view_block`, `parse_view_entry`, `parse_view_node`, `parse_element`, `parse_prop_arg`, `parse_view_if`, `parse_view_for`, `parse_view_match`, `parse_view_match_arm`, `parse_view_embed`. Pro-specific enforcement is four `if self.surface.pro()` guards inside those functions:
  1. `parse_component`: `= view_node` short form → E0002 in Pro ("Pro components require a braced body with a `view` member; the `= view_node` short form is Compact-only"), then still parses the node for recovery.
  2. `parse_state_decl`: missing `: type` → E0002 ("Pro state declarations require an explicit `: type`"); missing trailing `;` → E0002 ("Pro state declarations require a trailing `;`"). The state span includes the `;` in Pro (`"state n: I32 = x;"`).
  3. `parse_component_body`: a `let` member must be followed by `;` in Pro (`require_statement_separator`), and member separation uses `skip_newlines()` rather than `skip_separators()`.
  4. `parse_view_block`: in Pro every view entry (including a `let` entry) must be followed by `;` → E0002 ("Pro view entries require a trailing `;`"); newlines are skipped as trivia; a progress guard bumps on zero-width parses.
  5. `parse_prop_arg`: shorthand `NAME` → E0002 ("Pro property arguments require `name: expr`") in Pro, then builds the same shorthand AST node for recovery (X-25).
- New AST nodes: **none — reuses Compact AST**.
- Any AST field added: **none**. In particular no `visibility` field was added to `ComponentDecl`: visibility is already `Item.visibility` (shared with every item form), which is what §3.1/§3.2 require. Consequently no shared-AST shape change for 9A.1.3 to handle.
- Source span handling: unchanged convention — byte offsets via `Span::new(self.file, start, end)` on every node. New Pro spans verified by `pro_source_spans_cover_exact_byte_ranges` (state span `"state n: I32 = x;"` includes the terminator; body and view spans are brace-delimited).
- Compact parser untouched: **yes** for Compact behavior — every new branch is inside `if self.surface.pro()`; `surface.compact()` (Compact and Mixed) paths execute the identical prior code. The 489 pre-existing tests (including all 14 `ui_*` Compact parser tests) pass unchanged. One progress guard in `parse_view_block` is Pro-only for the same reason.
- Commit hash: `1fe3c82`

## 7. Step 4 — Tests

New test file: `compiler/nexa-parser/tests/ui_pro.rs` (integration test, 30 tests).

### A. Valid §10.2 Pro examples parsed (all four)
| Test | Spec example | §10.2 lines |
|---|---|---|
| `pro_valid_v07_toggle` | V-07 `Toggle` | 1627–1640 |
| `pro_valid_v08_status` | V-08 `Status` (enum state, match arms with blocks, three hooks) | 1646–1677 |
| `pro_valid_v09_login_form` | V-09 `LoginForm` (two-way bindings, derived, optional error, struct payload) | 1683–1713 |
| `pro_valid_v10_gallery` | V-10 `Gallery` (`Scroll`, `Image`, keyed loop, match arm with children) | 1719–1743 |
| `pro_valid_section_3_examples` | P-A / P-B / P-C | 393–447 |

All parse with zero diagnostics and `program.recovered == false`.

### B. Compact/Pro equivalence tests (§10.3 pairs)
| Test | Pair | Result |
|---|---|---|
| `pro_compact_equivalence_v11_counter` | V-11 `Counter` (lines 1752–1781) | **PASS** |
| `pro_compact_equivalence_v12_card` | V-12 `Card` (lines 1788–1815) | **PASS** |
| `pro_compact_equivalence_v13_pager` | V-13 `Pager` (lines 1822–1861) | **PASS** |
| `pro_compact_equivalence_with_explicit_annotations_in_both` | extra control: same explicit annotations in both surfaces | **PASS** |

The equivalence comparison canonicalises the shared AST with spans and `NodeId`s dropped, and normalises exactly the **documented** §3.1 surface differences (nothing else):
1. Property mode may be spelled before the name (Pro `borrow label: str`) or in type position (Compact `label: borrow str`); both lower to `PropMode::Borrow` + inner type. (`PropParam.mode` is `Borrow` in both; the type node differs: `TypeKind::Path` vs `TypeKind::Reference{Borrow}` — recorded as a shared-AST detail for 9A.1.3 to normalise via `types::apply_mode`/`normalize_ref`, which already erases `borrow str` → `str` and `borrow borrow T` → `borrow T`.)
2. `state` / `let` type annotations may be omitted in Compact (§3.1); normalised only in the omission case.
3. Closure parameter types (and parameter names/`_` wildcards) are surface spelling (§3.1 "closure parameter types in handlers"); comparison uses arity only at AST level. The closure body resolves identically.
4. Compact omits `;` and uses its newline/`;` separators; a trailing `expr;` statement in an expression block is normalised to the tail expression (mirrors Compact's implicit tail return and Pro's tail expressions, `COMPACT_PRO_EQUIVALENCE.md` §2).

No other difference was found: component name, visibility, generics, property list (names/modes/order), member kinds and order, view entries, element paths, property names/values, children, conditions, patterns, match arms and hook kinds are structurally identical.

### C. Invalid §11 Pro examples rejected
| Test | §11 case | Expected code | Result |
|---|---|---|---|
| `pro_invalid_x17_mut_property_mode` | X-17 `mut` property mode | E1013 | E1013 ✓ |
| `pro_invalid_x25_property_shorthand` | X-25 shorthand in Pro | E0002 | E0002 ✓ |
| `pro_invalid_x21_missing_view` | X-21 missing `view` | E0002 | E0002 ✓ |
| `pro_invalid_x06_state_in_view_block` | X-06 `state` in view | E0002 | errors ✓ |

### D. Regression
- Compact parser tests: all pass: **yes** (the 14 `ui_*` Compact parser tests and the 7 `closure_bug_repro` tests all pass).
- Core regression: all pass: **yes** (frontend fixtures, lexer, sema, HIR, MIR, codegen tests all pass).
- Full workspace at HEAD: **519 passed, 0 failed, 0 ignored**.

### E. Closure regression (untyped `|e|` in Pro UI)
- `pro_closure_typed_in_pro_ui_handler`: `move |e: ClickEvent|` parses in Pro UI, AST has `ExprKind::Closure { is_move: true }` — **yes**.
- `pro_closure_untyped_in_mixed_ui_handler`: `move |e|` parses in the Pro-shaped UI syntax under the Mixed surface (Pro itself requires explicit closure parameter types per §3.1, tested by `pro_rejects_untyped_closure_param`) — **yes**.
- `compact_untyped_wildcard_closure_still_parses`: `move |_|` in Compact UI still parses — **yes**.
- Note: in Pro, `move |_: ClickEvent|` also parses (manually verified); a zero-parameter handler in Pro is written `| |` per grammar note.

### F. Negative tests for Pro-specific syntax errors: **12**
`pro_rejects_missing_state_type`, `pro_rejects_missing_state_semicolon`, `pro_rejects_missing_view_entry_semicolon`, `pro_rejects_short_form_component`, `pro_rejects_untyped_closure_param`, `pro_rejects_missing_let_member_semicolon`, `pro_rejects_missing_view_let_semicolon`, `pro_rejects_visibility_inside_component_body`, `pro_rejects_malformed_state_type_annotation`, `pro_rejects_member_after_view`, `pro_rejects_second_view_member`, plus the 4 invalid-§11 tests above (and `pro_invalid_*` grouped under C).

### Spans / item-level constructs / contextual keyword: 3
`pro_source_spans_cover_exact_byte_ranges`, `pro_item_visibility_and_attributes_are_accepted`, `pro_component_keyword_stays_contextual`.

### Totals
- Total new tests: **30**
- Total workspace tests (before → after): **489 → 519**
- Commit hash (tests): `1fe3c82` (same commit as the parser).

## 8. Spec Corrections Made

1. **`docs/ui/UI_LANGUAGE.md` §2.1, §2.10, §3.3, §3.4, §4.5, §5.6, §6.x, §7.x, §8.x, §10.1, §10.3 (all `use ...}` lines in example code blocks)**
   - What was wrong: every `use ui::{...}` example line lacked the terminating `;`. Both grammar files' `use_decl` productions end in `";"` and the Core parser requires it in both surfaces (verified: `parse` on `use ui::{State, ClickEvent}` without `;` reports E0002 at the newline).
   - What was changed: added `;` to the 19 affected `use` lines inside `nx` code blocks (commit `b54062f`).
   - Why the parser was right: `use_decl = "use", path, [ "as", NAME ], ";" | ...` is normative in both `GRAMMAR_COMPACT.ebnf` and `GRAMMAR_PRO.ebnf`; Core examples (`examples/language/*.nx`) all use `;`. This is a documentation defect, not a parser bug.

2. **`docs/ui/UI_LANGUAGE.md` §3.3, §3.4, §7.4.1, §10.2 (Pro examples), §10.3 (Pro pairs)**
   - What was wrong: closure parameters named `_e` (17 occurrences: 14 code blocks + 1 prose mention + 2 in the desugared HIR illustration). LANGUAGE_SPEC §2.4 and the lexer (E0001) forbid identifiers beginning with `_`: "`_` alone is wildcard/discard, not a bindable identifier". The lexer therefore emits E0001 and the parse fails, independently of any UI rule.
   - What was changed: renamed `_e` → `e` (and the prose mention), committing `b54062f`. The desugared HIR illustration's internal `__h`/`__e` names were left as-is (they are compiler-generated commentary, not source).
   - Why the parser was right: the lexer's E0001 is a Core lexical rule; changing it would be a Core language change outside 9A.1.2 scope (LANGUAGE_SPEC §2.4 is normative; Part 1's §1.6 decision deliberately adds no new reserved words or touched lexical rules). `e` is a valid identifier and keeps the examples readable.

3. **Editorial clarification, `docs/specification/GRAMMAR_PRO.ebnf` §UI comment (commit `bcbe7de`)**
   - What was ambiguous: `view_entry = let_stmt | view_node, ";"` in §3.2 binds `;` only to `view_node` when read as EBNF, whereas the §3.1 table says Pro view entries are each terminated by `;` (and Pro `let_stmt` itself ends in `;`, so a `let` entry written as `let x: T = e;` already carries one terminator).
   - What was done: kept the §3.2 production text verbatim and added a grammar comment recording that the implementation applies the §3.1 rule uniformly to `let` entries. No new syntax was invented; a spec rewrite to `( let_stmt | view_node ), ";"` with a view-context `let_stmt` variant would be the cleaner long-term form and is suggested for the next UI spec touch.

No other §10 valid example failed to parse once corrections 1–2 were applied: all 13 components (V-01..V-13, including the Compact forms V-01..V-06, V-11..V-13 Compact sides) parse under their intended surface (Compact examples under `Surface::Compact`; Pro under `Surface::Pro`; the differences are the §3.1 ones). No §11 invalid example parsed without error among those in scope of 9A.1.2 (parser-level).

Note on §11 invalid examples beyond parser scope: X-01..X-05, X-07..X-16, X-18, X-22..X-24, X-26, X-27, X-28 are semantic (E0201/E0401/E1010/E1011/E1012/E1014/E1015/E1017/E1018/E0801) or runtime checks owned by 9A.1.3/9A.1.4+; they are expected to *parse* now. X-12 (`children: Vec<ui::Node>` with default borrow) is accepted by the parser and must be rejected semantically (E1013 in sema). X-17 and X-25, which are purely syntactic, are rejected.

## 9. Commits Created

1. **`bcbe7de`** — `docs(grammar): add Pro UI productions (additive)`
   - Files: `docs/specification/GRAMMAR_PRO.ebnf` (+56 lines, 0 deletions; 55-line UI section + comment)
2. **`b54062f`** — `docs(ui): fix Pro example closure parameter names and import semicolons`
   - Files: `docs/ui/UI_LANGUAGE.md` (33 insertions, 33 deletions — line-local fixes only)
3. **`1fe3c82`** — `feat(ui-parser): parse Pro UI component declarations (9A.1.2)`
   - Files: `compiler/nexa-parser/src/lib.rs` (+70/−5), `compiler/nexa-parser/tests/ui_pro.rs` (new, 1512 lines, 30 tests)
4. (This report, committed separately after the above.)

Note: Step 2 (lexer) produced no commit because no lexer change was required — see §5.

## 10. What Was NOT Done

- Semantic analysis / type checking (E1010–E1018 checks, element resolution, handler shape rule H, state owned-type check, duplicate hook check, `children` declaration check): 9A.1.3; out of scope. `ItemKind::Component` remains a no-op in `resolve.rs`.
- Compact/Pro **canonical HIR** equality (not just AST) for V-11..V-13: requires sema + HIR lowering for components (9A.1.3/9A.1.4); the AST-level equality is established here.
- State, events, lifecycle semantics; conditionals/lists semantics; codegen/runtime: later sub-phases.
- `nexa fmt` Pro UI round-trip: `nexa-format`'s `component_decl` still emits placeholder comments (`/* let */`, `view { /* ... */ }`) from Part 2; it was not extended in this session (formatting UI was not in scope). The formatter does compile and its exhaustiveness is unchanged because no AST variant was added.
- No ADR-0020 (contextual keywords / component model) — still deferred as noted in Part 2.
- `_e` as an identifier was not made legal; the examples were fixed instead (see §8.2).
- Mixed-surface UI semantics (a Pro-only rule in a `Surface::Mixed` parse) were not exhaustively specified; `surface.pro()` is false for Mixed, so Mixed accepts Compact conveniences (matches `Surface::compact()` semantics and the Core parser's treatment of Mixed).

## 11. Remaining OPEN Questions

13 UNCHANGED from Part 2. None touched in this session. No new OQ opened (the `view_entry` `;` placement is an editorial clarification, not a design question).

OPEN: OQ-UI-1, UI-2, UI-3, UI-4, UI-5, UI-6, UI-8, UI-9, UI-12, UI-13, UI-14, UI-16, UI-17.
RESOLVED (from Part 1): OQ-UI-7, UI-10, UI-11, UI-15.

## 12. Next Session Handoff

### What 9A.1.3 (semantic analysis) needs from this session
- Both parsers now emit the **same AST types** for the same component; `ComponentDecl` has no new fields. Visibility is `Item.visibility`; `PropParam.mode` is `PropMode::{Borrow,Take}` in both surfaces.
- **Normalisation 9A.1.3 must apply** (recorded in §7.B): for a Compact property `label: borrow str`, the AST is `PropParam { mode: Borrow, ty: TypeKind::Reference{Borrow, str} }`; for Pro `borrow label: str`, it is `PropParam { mode: Borrow, ty: TypeKind::Path(str) }`. `nexa-sema`'s `types::apply_mode` (borrow wraps in `Reference(Borrow, T)`) plus `normalize_ref` (which already erases `borrow str` → `str` and `borrow borrow T` → `borrow T`) make these the **same semantic type**; 9A.1.3 should compute the property's semantic type as `apply_mode(mode, ty)` and not compare `PropParam.ty` structurally between surfaces. (Alternatively, a small shared AST normalisation pass in the parser could erase `TypeKind::Reference{Borrow, _}` into the mode; not done here to avoid changing the shared AST or Compact output.)
- `StateDecl.ty` is `Option<Type>`: `Some` in Pro, `None` allowed in Compact; 9A.1.3 must infer `None` types.
- `PropArg.shorthand` is `true` only for Compact shorthand; Pro never produces it (rejected at parse).
- `ComponentBody::Short` is Compact-only (Pro rejects at parse); 9A.1.3 must still handle it for Compact/Mixed.

### Does 9A.1.3 now have both parsers producing equivalent ASTs?
**Yes** — structurally identical on the shared fields for V-11/V-12/V-13 (modulo spans and the four documented §3.1 normalisations). Byte-identical *canonical HIR* is not yet proven because HIR lowering for components does not exist (9A.1.3+).

### Any new limitations introduced
- Pro stricter than Compact on: state type annotation, `;` after state/let/view entries and let members, no property shorthand, no `= view_node` short form, typed closure parameters. All are spec-mandated (§3.1) and tested.
- `Surface::Mixed` accepts the Compact conveniences (same as Core parser behaviour for Mixed).
- The §3.2 `view_entry` production is implemented by the §3.1 prose rule (`let` entries require `;` in Pro); the EBNF should be disambiguated in a future spec edit.

### Recommended first task for 9A.1.3
Implement `ComponentInfo` registration + element resolution (`check_element`, E1014/E1015) and property type/mode checking (E1010/E1011/E1012/E1013) in `nexa-sema`, normalising `PropParam` mode/type via `apply_mode`/`normalize_ref` as described above; then add a sema-level Compact/Pro equivalence test on `typed HIR` shape for V-11 once HIR lowering lands (9A.1.4).

### Reminders
- **Re-provision toolchain**: `/tmp` is not persisted. Repeat Section 0 (PyPI `arena-rust-toolchain[all]==1.97.0`, extract data1–data3, `PYTHONPATH=/tmp/pyzstd` to decompress into `/tmp/arena-rust-installed`, `export PATH=/tmp/arena-rust-installed/prefix/bin:$PATH CARGO_HOME=/tmp/cargo-home`).
- **Verify commits**: `git log --oneline` should show `bcbe7de`, `b54062f`, `1fe3c82` (and this report's commit) on top of `1a1c6a7`.
- Branch: `arena/d1e44d90-nexa` (this session's branch). Do not switch branches.
- The repo is a shallow clone: prior work is squashed into `1a1c6a7`; verify by file content, not by individual hashes.

## 13. Final Honest Assessment

**What works**
- `GRAMMAR_PRO.ebnf` has an additive, clearly marked UI section mirroring the Compact one with the Pro-only differences of §3.1, with no existing production modified.
- The shared parser now enforces the Pro rules: explicit state type, `;` terminators, no shorthand property args, no short-form component bodies, typed closure parameters, plus unchanged Compact behavior.
- 30 new tests: all four §10.2 Pro examples, §3.3 P-A..P-C, three §10.3 Compact/Pro pairs structurally identical, four §11 parser-level invalid cases with the expected codes, untyped and typed closure regressions, 12 Pro-specific negative tests, span/visibility/contextual-keyword checks.
- Full workspace: 519 passed, 0 failed (baseline 489).
- Two real spec defects were found and fixed (illegal `_e` identifiers; missing `;` on `use`), and one editorial ambiguity recorded (`view_entry` `;`).

**What does not (yet)**
- No semantic checking: components are parsed and ignored by `resolve.rs`; all E1010–E1018 diagnostics remain unimplemented.
- No HIR lowering for components: canonical-HIR equivalence for UI pairs cannot be tested yet; the AST-level equivalence test normalises the documented §3.1 differences.
- `nexa fmt` does not round-trip UI components (placeholder output from Part 2).
- Pro `StateDecl` type annotation vs Compact inference is an AST-level difference by design (normalised in tests); 9A.1.3 must apply the same normalisation (via `apply_mode`/`normalize_ref`).
- `Mix`/`Mixed` surface accepts Compact conveniences inside UI components (consistent with Core `Mixed`, but untested edge cases).

**What must happen next**
1. 9A.1.3: sema for components — `ComponentInfo`, element resolution, property checks (E1010–E1014), hook uniqueness (E1016), state owned-type (E1018), handler shape (rule H), with the `PropParam` mode/type normalisation above.
2. 9A.1.4 onward: HIR lowering (desugaring per §9.3) and then canonical-HIR equivalence tests for the §10.3 pairs.
3. Optional: extend `nexa-format` to print UI components in both surfaces so `--surface pro`/`compact` conversion works for UI.
4. Spec edit: disambiguate `view_entry` in §3.2 (see §8.3).
