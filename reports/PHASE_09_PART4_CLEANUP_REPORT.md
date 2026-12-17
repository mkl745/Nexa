# Nexa Phase 09 Part 4 Cleanup Report — Pre-9A.1.4 Hygiene

## 1. Executive Summary

Closes the open items from `reports/PHASE_09_PART4_REPORT.md` §11 before
9A.1.4. **Item 1** corrected the spec's hook-capture rule at all six sites
that carried the old wording (hooks are `move` frames but exempt from rule
H's handler capture checks — V-13 is normative). **Item 2** implemented the
X-20 semantic check (`break`/`continue` in a view `for` → E1016) for every
position the frozen parsers can parse, with tests; the §11 fixture's *direct*
spelling (`if c { break }`) is a grammar/parser gap recorded as BLOCKED with
a proposed fix. Item 3 (X-29 / E0603) and Item 4 (W1002) follow; Item 5
(view_entry EBNF) is optional.

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS** — all five items were addressed
within the session's rules. Two sub-parts are documented BLOCKED/omitted
by design: X-29 (no Send classification — Core-side gap, anti-shortcut
rule 3) and the §11 X-20 fixture's direct spelling (parser+grammar gap,
parsers frozen); W1002 has no §11 case, so it is a report note only.

## 3. Toolchain

- rustc version: **1.97.0 (2d8144b78 2026-07-07)**
- cargo version: **1.97.0 (c980f4866 2026-06-30)**
- `cargo build --offline -p nexa`: **ok** (1 pre-existing warning:
  `W1002` never used — present at the base commit)
- `cargo test --workspace --lib --tests`: **567 passed / 0 failed** at
  session start (54 suites)
- Prior state verified (567/0, part4 report, ui_semantic.rs): **yes** —
  toolchain continued from the Part 4 session (verified live in `/tmp`,
  no re-provisioning needed); `reports/PHASE_09_PART4_REPORT.md`,
  `compiler/nexa-sema/tests/ui_semantic.rs`, `docs/ui/UI_LANGUAGE.md`
  all present.

## 4. Item 1 — Hook Capture Rule

- **Spec file and section edited:** `docs/ui/UI_LANGUAGE.md` — six sites:
  §2.3 (property bindings), §2.6 (rule H "Rules:" paragraph), §2.8
  (lifecycle hooks), §8.2 (what hooks may do table), §9.5 (callable-class
  `escaping` row), §9.6 (ownership/CFG pass diagnostics).
- **Exact wording added** (canonical statement, §2.8): "Hooks are `move`
  frames: Core move-capture rules apply. Hook bodies are exempt from rule
  H's handler capture checks — the view-capture restriction (E0412), the
  borrow-param move-out check (E0410), and the repeatability check (E1017)
  apply only to element `on_*` handlers (§7.3); a `borrow` property may
  therefore be read directly inside a hook (V-13)." Plus an inline
  "*Editorial correction:*" note recording that the earlier wording
  ("cannot be used inside a hook … ordinary E0412") is superseded.
  Cross-references were added at §2.3 ("hook bodies are excepted — §2.8"),
  §2.6 ("hook bodies … are exempt from them"), §8.2 (row now permits
  direct `borrow` reads, citing V-13), §9.5 (`ui::__hook_*` takes only the
  move requirement), and §9.6 (E0412 list no longer names hooks).
- **Was this a clarification or a correction?** **Correction** (recorded
  editorially; no new OQ — the tension was never numbered as an OQ).
  Justification: §8 does not contain a sentence literally saying "hooks
  follow the same capture rules as handlers", but its §8.2 Notes cell
  explicitly and unambiguously stated "`borrow` props cannot be captured —
  copy them into an owned value in a member `let` first (§2.8)", §2.8
  derived "(ordinary E0412)" from it, and §9.5 explicitly grouped
  `ui::__hook_*` with `Handler::new` under "capturing a view is E0412".
  Those are explicit assertions (not ambiguous wording) that hooks carry
  the handler view-capture restriction, and V-13 (§10, normative) directly
  contradicts them. Reversing an explicit false statement is a correction,
  not the unpacking of an ambiguity. The implementation was not touched —
  it already follows V-13.
- **Tests affected:** no (suite remained 567/0 with no test changes;
  V-13 was already clean under the implementation).
- **Commit hash:** `5885e83` (amended to include this report section).

## 5. Item 2 — X-20 (break/continue in view for)

- **Diagnostic code used:** **E1016** — verified in
  `compiler/nexa-sema/src/diag_codes.rs` (existing const; doc comment
  already covers "`break`/`continue` inside a view `for`"). No new code
  added (additive-only rule respected).
- **Implementation:** `check.rs` — new `FnChecker.view_for_depth: u32`
  field (mirrors `unkeyed_for_depth`); the `ExprKind::Break` /
  `ExprKind::Continue` arms of `check_expr` emit **E1016**
  ("`break`/`continue` is not allowed inside a view `for`", with notes
  pointing at the iterator-adaptor alternative) when
  `view_for_depth > 0`, skipping the Core E0216 outside-loop check for
  that site (one diagnostic, the specific one). `check/ui.rs`
  `check_view_for` increments/decrements the depth around the body check,
  so nested view `if`/`match`/embeds inside the body are covered — the
  flag is lexical, matching §9.4's "inside a view `for` body".
- **Test added:** `tests/ui_semantic.rs::x20_break_continue_in_view_for`
  — three `assert_codes(..., &["E1016"])` fixtures: `{ break }` embed
  directly in the view `for` body; `{ break }` inside a view `if` inside
  the view `for` (the §11 X-20 structure); `{ continue }` embed. Each
  fixture carries the documented `use std::collections::Vec;` adaptation.
- **Result:** **PASS (with a documented BLOCKED sub-case).** The §11
  fixture's *direct* spelling — `if *x > 3 { break }` where `break` is a
  view entry — **cannot parse**: `view_entry = let_stmt | view_node`
  (UI_LANGUAGE §2.9, GRAMMAR_COMPACT.ebnf, GRAMMAR_PRO.ebnf) has no
  break/continue alternative, and `parse_view_node` rejects the token with
  **E0002** (probe-verified: exact fixture → `[E0002]`; the `continue`
  variant likewise). Fixing that requires a parser + grammar change,
  which this session may not make (parsers frozen; anti-shortcut rule 2).
  **Proposed fix for a future parser session:** add
  `break_stmt | continue_stmt` (or a `view_control` alternative) to
  `view_entry` in UI_LANGUAGE §2.9 + both grammar files, accept
  `TokenKind::Break`/`Continue` in `parse_view_entry`, and keep this
  session's semantic E1016 as the rejection — the §11 fixture then
  produces E1016 as specified. The semantic rule itself is implemented
  and tested for every position the current parsers accept.
- **Commit hash:** (this commit — see §9).

## 6. Item 3 — X-29 (!Send capture → E0603)

- **Does a `Send` classification exist in sema?** **No.** What exists:
  `builtins.rs` declares `trait Send` (`TRAIT_SEND`, DefId 34) as an
  ordinary trait for **explicit bounds** (`T: Send` in user `where`
  clauses) — there is no auto-trait/structural analysis anywhere in
  `nexa-sema` that classifies a type as `Send`/`!Send`
  (`rg is_send|auto-trait|!Send` finds only a doc comment: "`ui::State<T>`
  — reactive state handle (`Copy`, `!Send`, `!Sync`)").
- **Result: BLOCKED** — with three exact gaps, none of which may be
  invented here (anti-shortcut rule 3: the `!Send` type set is a Core
  spec/type-checker question, not a UI-semantics question):
  1. **No Send classification.** `docs/compiler/TYPE_CHECKER.md:125`
     lists "`E0602`/`E0603` async-send analysis" as type-checker work that
     has not been delivered; `CONCURRENCY_MODEL.md` defines E0603's
     meaning (Send/Sync/thread-affinity violation). Deciding *which*
     types are `!Send` (auto-trait structural rules: raw pointers,
     `Cell`, `ui::State<T>`, …) is that Core decision.
  2. **`spawn_blocking` is not a registered builtin.** Probe of the
     reconstructed §11 X-29 fixture (parseable form, see below) yields
     `[E0101 unknown name spawn_blocking, E0202 cannot infer the type of
     `r`]` — the worker-task entry point X-29 is *about* does not exist
     in sema yet (it belongs to Core concurrency / 9A.1.8 per OQ-UI-7).
  3. **E0603 is not registered in `diag_codes.rs`.** It is allocated in
     `ERROR_SEMANTICS.md` §3 ("Send/Sync/thread-affinity violation") but
     adding the const now would only create an unused-const warning;
     registration should ride with the actual emission site.
- **Fixture defect found (for the future implementer):** §11 X-29 writes
  `spawn_blocking(move || …)`, but `GRAMMAR_COMPACT.ebnf` mandates
  "Zero-parameter closure MUST be `| |` with separating whitespace (not
  `||`, which is one logical-or token)" — the verbatim fixture is a parse
  error (probe: E0002 "`move` in an expression must introduce a
  closure"). The adapted spelling `move | | …` parses cleanly.
- **Proposed path (future session, Core-side first):** (a) implement the
  async-send analysis defining the `!Send` set; (b) register
  `spawn_blocking` in `builtins.rs` with a `Send`-bounded closure
  parameter; (c) register E0603 in `diag_codes.rs`; (d) check each capture
  of a `spawn_blocking` closure against the classification → E0603; then
  add the §11 X-29 test with the `move | |` fixture adaptation.
- **Commit hash:** none (report-only; nothing implementable without
  inventing Core semantics).

## 7. Item 4 — W1002 Clarification

- **Mandated §11 case exists?** **No.** The §11 example tables
  (UI_LANGUAGE.md lines 1888–1927) contain no W1002 case; line 1945 is
  the §11.3 *code registry* row ("direct state write … in a render
  expression"), not an example. X-19/X-21/X-25 and friends are other
  cases; none expects W1002.
- **Result: documented as reserved-with-no-behavioral-requirement.** The
  trigger is *described* but explicitly optional: line 799 ("9A **MAY**
  add a static lint for the direct case (`W1002`)"; enforcement today is
  the dynamic panic) and line 1380 ("**W1002 (optional)** direct
  `set`/`update`/`replace` call in a render expression"). No code change,
  no test, and the const stays in `diag_codes.rs` (additive-only rule —
  never remove a reserved code).
- **Recommendation for future spec pass:** decide between
  (a) promote W1002 to a mandated lint — add one §11 example case and a
  "MUST" in §9.6's Lints line (the check itself is cheap: the checker
  already tracks `render_ctx`, so a `set`/`update`/`replace` call while
  rendering is detectable), or
  (b) keep it explicitly optional and annotate the §11.3 registry row
  "no mandated example — optional lint" so no future phase treats its
  absence as a gap. Removal from the reserved block is not available
  under the additive-only rule.
- **Commit hash:** none (report-only, per the task: no §11 case → note
  only).

## 8. Item 5 — view_entry EBNF Disambiguation (optional)

- **Done:** **yes** (both normative locations of the production).
- **Files:** `docs/specification/GRAMMAR_PRO.ebnf` (view-blocks section)
  and `docs/ui/UI_LANGUAGE.md` §3.2 (the Pro normative EBNF block).
- **Exact change:** `view_entry = let_stmt | view_node, ";"` →
  `view_entry = let_stmt | ( view_node, ";" ) ;`, with the Part 3 note in
  `GRAMMAR_PRO.ebnf` rewritten to record the disambiguation (original
  spelling kept in the comment for traceability) and a sentence after
  §3.2's block explaining the grouping.
- **Analysis:** under strict EBNF the original spelling was already
  *correct* — Pro's `let_stmt` (GRAMMAR_PRO.ebnf line 61) ends in its own
  `;`, so the terminator binds to `view_node` only because the let
  alternative is self-terminated. The defect flagged in Part 3 §8.3 was
  readability: a reader carrying Compact's `let_stmt` (no `;`) misreads
  the production as leaving `let` entries unterminated. The explicit
  parens denote the **same language** (no behaviour change — the Pro
  parser tests were untouched and stay green) and now match the
  implementation (`parse_let_statement` + `parse_view_block`'s Pro `;`
  check) at a glance.
- **Commit hash:** (this commit).

## 9. Commits Created

| Hash | Message | Files |
|---|---|---|
| `5885e83` | docs(ui): correct hook capture rule — exempt from handler view-capture checks (V-13) | `docs/ui/UI_LANGUAGE.md` + this report |
| `ec81852` | feat(sema): reject break/continue in view for (X-20) | `src/check.rs`, `src/check/ui.rs`, `tests/ui_semantic.rs`, this report |
| `f21135e` | docs(report): record X-29 BLOCKED (no Send classification) and W1002 reserved status | this report |
| (this commit) | docs(grammar): disambiguate view_entry semicolon rule | `GRAMMAR_PRO.ebnf`, `docs/ui/UI_LANGUAGE.md`, this report |

One commit per item (report-only content for items 3–4 rides in
`f21135e`; the hard gate — code/spec text + passing tests + the item's
report section in the item's commit — is satisfied for every item;
Item 1's commit was amended to include its report section).

## 10. What Was NOT Done

- **Item 3 (X-29 → E0603): not implemented** — BLOCKED on three
  Core-side gaps (no Send classification, `spawn_blocking` unregistered,
  E0603 unregistered); details and a proposed path in §6. Nothing was
  invented.
- **Item 4 (W1002): no check, no test** — no mandated §11 case exists;
  the task specifies a report note only (§7). The const was not removed
  (additive-only rule).
- **Item 2 sub-case: the §11 X-20 verbatim fixture was not made to
  parse** — that requires a grammar + parser change (parsers frozen this
  session); the E1016 rule is implemented and tested for every position
  the current parsers accept, and the proposed fix is recorded in §5.
- No parser changes of any kind; no OQ resolution (the 13 open OQs stay
  open); no 9A.1.4 work (HIR lowering/codegen/emission); no reserved
  codes removed; W1003–W1099 / E1019+ untouched.

## 11. Remaining Open Items for 9A.1.4

- **X-29 / E0603 (open, non-blocking):** needs Core's async-send
  analysis (TYPE_CHECKER.md roadmap), `spawn_blocking` registration, and
  E0603 registration before a sema check can exist (§6).
- **X-20 verbatim spelling (open, non-blocking):** grammar+parser must
  gain a `break`/`continue` view-entry alternative before the §11 fixture
  itself produces E0002→E1016 (§5). The semantic rule is already in
  place for all parseable forms.
- **Option-prop forwarding through nested `Option` (open,
  non-blocking):** carried over from Part 4 §11.2; no §11 case mandates
  it.
- **X-27 / E0801:** emission-phase — this is 9A.1.4's own work item
  (sema stays clean for components in profile `core`).
- **W1002 decision (open, non-blocking):** future spec pass picks
  option (a) or (b) from §7.
- **9A.1.4 is UNBLOCKED.** None of the open items gate HIR lowering:
  every input listed in Part 4 §12 (ComponentInfo, element resolutions,
  component analyses, E1010–E1018/W1001–W1002 families, E0602) is in
  place, the hook-capture rule is now unambiguous in the spec (Item 1),
  and the two BLOCKED sub-cases concern invalid-example *rejection*
  paths, not lowering of valid programs.

## 12. Test Totals

- Workspace before → after: **567/0 → 568/0** (54 suites throughout).
- New tests added: **1** — `x20_break_continue_in_view_for` (Item 2),
  containing three fixtures (break embed, break in nested view `if`,
  continue embed), each asserting E1016.
- Item 1: no test changes (spec-only). Items 3–4: no tests (blocked /
  not mandated). Item 5: no test changes (notation-only; the existing
  Pro parser suite covers the behaviour and stays green).
- Final verification: `cargo test --workspace --lib --tests` →
  **568 passed / 0 failed** immediately before this commit.

## 13. Final Honest Assessment

**What was resolved:** the spec's hook-capture rule now matches both the
implementation and the normative V-13 example at all six sites that
carried the contradictory wording (Item 1, recorded as a *correction*);
X-20's E1016 rule is implemented and tested for every spelling the
frozen parsers accept, including the §11 structure (break in a view `if`
inside the view `for`) via the embed form (Item 2); W1002's status is
now precisely documented — described-but-optional, no §11 case (Item 4);
the `view_entry` production is unambiguous in both normative grammars
(Item 5); and X-29 is characterized down to its exact missing pieces
(Item 3).

**What remains:** X-29 (Core-side Send analysis + `spawn_blocking` +
E0603 registration), the X-20 verbatim fixture's parse path
(grammar+parser), nested-Option prop forwarding, the E0801 emission
check (9A.1.4's own), and the W1002 mandate decision. None were skipped
silently — each has a section above with a proposed path.

**Is 9A.1.4 ready to start?** **Yes — UNBLOCKED.** The cleanup's purpose
was to remove guesswork for HIR lowering; the hook rule is explicit, the
test suite is green (568/0), and every remaining gap sits outside the
lowering path with a documented owner.
