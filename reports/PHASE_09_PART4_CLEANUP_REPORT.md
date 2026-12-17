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

**PENDING** — items 3–5 and the final totals are completed in later commits
of this session (each item's section lands in that item's commit).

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

PENDING

## 7. Item 4 — W1002 Clarification

PENDING

## 8. Item 5 — view_entry EBNF Disambiguation (optional)

PENDING

## 9. Commits Created

| Hash | Message | Files |
|---|---|---|
| `5885e83` | docs(ui): correct hook capture rule — exempt from handler view-capture checks (V-13) | `docs/ui/UI_LANGUAGE.md` + this report |
| (this commit) | feat(sema): reject break/continue in view for (X-20) | `check.rs`, `check/ui.rs`, `tests/ui_semantic.rs`, this report |
| (pending) | … | … |

## 10. What Was NOT Done

PENDING (finalized at session end).

## 11. Remaining Open Items for 9A.1.4

PENDING (finalized at session end).

## 12. Test Totals

- Workspace before → after: **567/0 → 568/0** (54 suites; +1 test =
  `x20_break_continue_in_view_for`).
- New tests added: 1 (Item 2). Item 1: no test changes.

## 13. Final Honest Assessment

PENDING (finalized at session end).
